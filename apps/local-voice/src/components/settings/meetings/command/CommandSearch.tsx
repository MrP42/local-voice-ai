import React, { useEffect, useId, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import {
  ArrowLeft,
  Clock,
  CornerDownLeft,
  FileText,
  Folder,
  NotebookPen,
  Presentation,
  Search,
} from "lucide-react";
import type { ChunkSource, Meeting, MeetingSearchItem } from "@/bindings";
import { formatMeetingTimestamp } from "@/lib/meetingDate";
import {
  COMMAND_KEY_MAC,
  COMMAND_KEY_ARIA,
  groupHits,
  highlightParts,
  isCommandCloseKey,
  isCommandCombo,
  matchesQuery,
  snippetParts,
  snippetText,
  stepIndex,
  type HitGroup,
  type TextPart,
} from "./commandModel";
import {
  COMMAND_TRIGGER_TESTID,
  useCommandKeyLabel,
  useCommandResults,
  useRecentMeetings,
} from "./useCommandSearch";

/** Ein Befehl des Felds (eine Aktion, die es im Modul schon gibt). */
export interface CommandAction {
  id: string;
  label: string;
  icon: React.ReactNode;
  /** Nicht ausführbar (z. B. Aufnahme läuft schon); `reason` steht daneben. */
  disabled?: boolean;
  reason?: string;
  /** Mit Eingabe immer zeigen, auch wenn der Text nicht passt (Fragen an alle). */
  always?: boolean;
  run: () => void;
}

/** Wohin eine gewählte Aufnahme führt: Fundstelle und Eingabe. */
export interface MeetingTarget {
  meeting: Meeting;
  source: ChunkSource | null;
  query: string;
  startMs: number | null;
}

interface CommandSearchProps {
  onClose: () => void;
  actions: CommandAction[];
  projects: { id: string; name: string }[];
  onOpenMeeting: (target: MeetingTarget) => void;
  onGoToProject: (id: string) => void;
}

type SectionId = HitGroup | "commands" | "recent" | "projects";

type Option =
  | {
      key: string;
      kind: "meeting";
      item: MeetingSearchItem;
      group: HitGroup | "recent";
    }
  | { key: string; kind: "action"; action: CommandAction }
  | { key: string; kind: "project"; id: string; name: string }
  | { key: string; kind: "projectMode" };

interface Section {
  id: SectionId;
  label: string;
  options: Option[];
}

const FOCUS_RING =
  "focus:outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-1 focus-visible:outline-logo-primary";

const Parts: React.FC<{ parts: TextPart[] }> = ({ parts }) => (
  <>
    {parts.map((part, i) =>
      part.marked ? (
        <mark
          key={i}
          data-command-mark=""
          className="bg-transparent font-semibold text-text"
        >
          {part.text}
        </mark>
      ) : (
        <React.Fragment key={i}>{part.text}</React.Fragment>
      ),
    )}
  </>
);

/**
 * lva#1029 (Y7): „Suche und Befehle“ (Strg+K). Ein modales Feld mittig oben: Eingabe
 * (combobox) und darunter gruppierte Ergebnisse (listbox) aus der bestehenden
 * Listensuche (Titel, Notizen, Transkript, Folien) und den Aktionen des Moduls. Ohne
 * Eingabe: Befehle und „Zuletzt“. Pfeil auf/ab blättert umlaufend, Enter führt aus,
 * Esc schließt (aus „Gehe zu Projekt …“ erst zurück). Der Fokus bleibt in der Eingabe
 * (Fokusfalle); Strg+J und Strg+F wirken dahinter nicht.
 */
export const CommandSearch: React.FC<CommandSearchProps> = ({
  onClose,
  actions,
  projects,
  onOpenMeeting,
  onGoToProject,
}) => {
  const { t, i18n } = useTranslation();
  const inputRef = useRef<HTMLInputElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const baseId = useId();
  const listId = `${baseId}-list`;
  const [mode, setMode] = useState<"all" | "projects">("all");
  const [query, setQuery] = useState("");
  const [activeKey, setActiveKey] = useState<string | null>(null);
  const results = useCommandResults(mode === "all" ? query : "");
  const recent = useRecentMeetings();
  const text = query.trim();

  useEffect(() => {
    inputRef.current?.focus({ preventScroll: true });
  }, []);

  // Fokusfalle: was immer den Fokus aus dem Feld zieht, er kehrt in die Eingabe zurück.
  useEffect(() => {
    const onFocusIn = (event: FocusEvent) => {
      const target = event.target;
      if (target instanceof Node && dialogRef.current?.contains(target)) return;
      inputRef.current?.focus({ preventScroll: true });
    };
    document.addEventListener("focusin", onFocusIn);
    return () => document.removeEventListener("focusin", onFocusIn);
  }, []);

  const sourceLabel = (source: ChunkSource | null) =>
    source ? t(`meetings.search.hitSource.${source}`) : "";

  const sections = useMemo<Section[]>(() => {
    if (mode === "projects") {
      return [
        {
          id: "projects",
          label: t("meetings.command.groups.projects"),
          options: projects
            .filter((p) => matchesQuery(p.name, text))
            .map((p) => ({
              key: `project:${p.id}`,
              kind: "project" as const,
              id: p.id,
              name: p.name,
            })),
        },
      ];
    }
    const list: Section[] = [];
    if (text !== "") {
      // Treffer gehören zur aktuellen Eingabe (beim Tippen bleiben die vorigen kurz stehen).
      for (const { group, items } of groupHits(results.items)) {
        list.push({
          id: group,
          label: t(`meetings.command.groups.${group}`),
          options: items.map((item) => ({
            key: `hit:${item.meeting.id}`,
            kind: "meeting" as const,
            item,
            group,
          })),
        });
      }
    }
    const commandOptions: Option[] = actions
      .filter((a) => text === "" || a.always || matchesQuery(a.label, text))
      .map((action) => ({
        key: `action:${action.id}`,
        kind: "action" as const,
        action,
      }));
    if (text === "") {
      if (projects.length > 0)
        commandOptions.push({ key: "projectMode", kind: "projectMode" });
    } else {
      for (const p of projects) {
        if (matchesQuery(p.name, text))
          commandOptions.push({
            key: `project:${p.id}`,
            kind: "project",
            id: p.id,
            name: p.name,
          });
      }
    }
    if (commandOptions.length > 0)
      list.push({
        id: "commands",
        label: t("meetings.command.groups.commands"),
        options: commandOptions,
      });
    if (text === "" && recent.length > 0)
      list.push({
        id: "recent",
        label: t("meetings.command.groups.recent"),
        options: recent.map((meeting) => ({
          key: `recent:${meeting.id}`,
          kind: "meeting" as const,
          item: { meeting, snippet: null, hit_source: null, hit_start_ms: null },
          group: "recent" as const,
        })),
      });
    return list;
  }, [mode, projects, text, results.items, actions, recent, t]);

  const flat = useMemo(() => sections.flatMap((s) => s.options), [sections]);
  const activeIndex = Math.max(
    0,
    flat.findIndex((o) => o.key === activeKey),
  );
  const active = flat.length > 0 ? flat[activeIndex] : null;
  const optionId = (key: string) =>
    `${baseId}-opt-${key.replace(/[^a-zA-Z0-9_-]/g, "_")}`;

  // Die aktive Zeile bleibt sichtbar.
  useEffect(() => {
    if (!active) return;
    listRef.current
      ?.querySelector<HTMLElement>(`[id="${optionId(active.key)}"]`)
      ?.scrollIntoView({ block: "nearest" });
    // optionId hängt nur an baseId.
  }, [active?.key]);

  const run = (option: Option) => {
    switch (option.kind) {
      case "projectMode":
        setMode("projects");
        setQuery("");
        setActiveKey(null);
        return;
      case "project":
        onClose();
        onGoToProject(option.id);
        return;
      case "action":
        if (option.action.disabled) return;
        option.action.run();
        onClose();
        return;
      case "meeting":
        onOpenMeeting({
          meeting: option.item.meeting,
          source: option.group === "recent" ? null : option.item.hit_source,
          query: results.query,
          startMs: option.item.hit_start_ms ?? null,
        });
        onClose();
        return;
    }
  };

  const leaveProjects = () => {
    setMode("all");
    setQuery("");
    setActiveKey("projectMode");
  };

  const onKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    // lva#1061: wie beim Öffnen (ohne Umschalt/Alt/weitere Modifikatortaste); gehalten
    // schließt es nicht, die Wiederholung wird nur verbraucht.
    if (isCommandCloseKey(event.nativeEvent)) {
      event.preventDefault();
      event.stopPropagation();
      onClose();
      return;
    }
    if (event.nativeEvent.repeat && isCommandCombo(event.nativeEvent)) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    switch (event.key) {
      case "Escape":
        event.preventDefault();
        event.stopPropagation();
        if (mode === "projects") leaveProjects();
        else onClose();
        return;
      case "ArrowDown":
      case "ArrowUp": {
        event.preventDefault();
        event.stopPropagation();
        const next = stepIndex(
          active ? activeIndex : -1,
          event.key === "ArrowDown" ? 1 : -1,
          flat.length,
        );
        if (next >= 0) setActiveKey(flat[next].key);
        return;
      }
      case "Enter":
        event.preventDefault();
        event.stopPropagation();
        if (active) run(active);
        return;
      case "Tab":
        // Fokusfalle: es gibt nur die Eingabe.
        event.preventDefault();
        event.stopPropagation();
        return;
      case "Backspace":
        if (mode === "projects" && query === "") {
          event.preventDefault();
          leaveProjects();
        }
        return;
    }
    // Tippen gehört dem Feld: keine Kürzel der Seite dahinter.
    if (!event.ctrlKey && !event.metaKey && !event.altKey)
      event.stopPropagation();
  };

  const hitCount = text !== "" && mode === "all" ? results.items.length : 0;
  const status =
    mode === "projects"
      ? t("meetings.command.count", { count: flat.length })
      : text === ""
        ? ""
        : results.status === "error"
          ? t("meetings.command.error")
          : results.status === "done" && results.query === text
            ? hitCount === 0
              ? t("meetings.command.none")
              : t("meetings.command.count", { count: hitCount })
            : t("meetings.command.loading");

  // Sichtbarer Hinweis über den Befehlen (Laden, keine Treffer, Fehler).
  const notice =
    mode !== "all" || text === ""
      ? null
      : results.status === "error"
        ? { kind: "error", text: t("meetings.command.error") }
        : results.status === "loading" && results.items.length === 0
          ? { kind: "loading", text: t("meetings.command.loading") }
          : results.status === "done" && results.items.length === 0
            ? {
                kind: "none",
                text: t("meetings.command.noneFor", { query: results.query }),
              }
            : null;

  const meetingRow = (
    option: Extract<Option, { kind: "meeting" }>,
    selected: boolean,
  ) => {
    const { meeting, snippet, hit_source } = option.item;
    const sep = t("meetings.command.separator");
    const ts = meeting.started_at ?? meeting.created_at;
    const date = formatMeetingTimestamp(ts, i18n.language, "compact");
    const showSnippet =
      snippet !== null &&
      snippetText(snippet).trim() !== meeting.title.trim() &&
      option.group !== "recent";
    const Icon =
      option.group === "recent"
        ? Clock
        : option.group === "notes"
          ? NotebookPen
          : option.group === "slides"
            ? Presentation
            : FileText;
    return (
      <>
        <Icon
          width={16}
          height={16}
          aria-hidden="true"
          className="mt-0.5 shrink-0 text-text/80"
        />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-sm text-text">
            <Parts
              parts={
                option.group === "title"
                  ? highlightParts(meeting.title, results.query)
                  : [{ text: meeting.title, marked: false }]
              }
            />
          </span>
          <span
            className="block truncate text-xs text-text/80"
            data-testid="command-option-meta"
          >
            {date}
            {option.group !== "recent" && option.group !== "title" && (
              <>
                {sep}
                {sourceLabel(hit_source)}
              </>
            )}
            {showSnippet && (
              <>
                {sep}
                <span data-testid="command-option-snippet">
                  {t("meetings.command.quoteOpen")}
                  <Parts parts={snippetParts(snippet)} />
                  {t("meetings.command.quoteClose")}
                </span>
              </>
            )}
          </span>
        </span>
        {selected && (
          <span
            aria-hidden="true"
            className="ms-2 hidden shrink-0 items-center gap-1 self-center text-xs text-text/80 sm:inline-flex"
          >
            <CornerDownLeft width={12} height={12} />
            {t("meetings.command.open")}
          </span>
        )}
      </>
    );
  };

  const optionBody = (option: Option, selected: boolean) => {
    switch (option.kind) {
      case "meeting":
        return meetingRow(option, selected);
      case "action":
        return (
          <>
            <span
              aria-hidden="true"
              className="mt-0.5 shrink-0 text-text/80 [&>svg]:h-4 [&>svg]:w-4"
            >
              {option.action.icon}
            </span>
            <span className="min-w-0 flex-1">
              <span className="block truncate text-sm text-text">
                {option.action.label}
              </span>
              {option.action.disabled && option.action.reason && (
                <span className="block truncate text-xs text-text/80">
                  {option.action.reason}
                </span>
              )}
            </span>
          </>
        );
      case "project":
        return (
          <>
            <Folder
              width={16}
              height={16}
              aria-hidden="true"
              className="mt-0.5 shrink-0 text-text/80"
            />
            <span className="min-w-0 flex-1 truncate text-sm text-text">
              {mode === "projects"
                ? option.name
                : t("meetings.command.goToProjectNamed", { name: option.name })}
            </span>
          </>
        );
      case "projectMode":
        return (
          <>
            <Folder
              width={16}
              height={16}
              aria-hidden="true"
              className="mt-0.5 shrink-0 text-text/80"
            />
            <span className="min-w-0 flex-1 truncate text-sm text-text">
              {t("meetings.command.goToProject")}
            </span>
          </>
        );
    }
  };

  return createPortal(
    <div
      className="fixed inset-0 z-50"
      data-testid="command-search-layer"
      onMouseDown={(event) => {
        // Klick neben das Feld schließt (Hintergrund).
        if (event.target === event.currentTarget) {
          event.preventDefault();
          onClose();
        }
      }}
    >
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-0 bg-black/30"
      />
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t("meetings.command.dialog")}
        data-testid="command-search"
        onKeyDown={onKeyDown}
        className="absolute start-1/2 top-[max(0.75rem,8vh)] flex max-h-[min(36rem,calc(100%-1.5rem))] w-[min(40rem,calc(100%-2rem))] -translate-x-1/2 flex-col overflow-hidden rounded-xl border border-mid-gray/30 bg-background text-text shadow-2xl rtl:translate-x-1/2"
      >
        <div className="flex shrink-0 items-center gap-2 border-b border-mid-gray/30 px-3">
          {mode === "projects" ? (
            <button
              type="button"
              tabIndex={-1}
              onMouseDown={(event) => event.preventDefault()}
              onClick={leaveProjects}
              aria-label={t("meetings.command.back")}
              title={t("meetings.command.back")}
              data-testid="command-back"
              className={`inline-flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-text/80 hover:bg-mid-gray/15 hover:text-text ${FOCUS_RING}`}
            >
              <ArrowLeft width={16} height={16} aria-hidden="true" />
            </button>
          ) : (
            <Search
              width={18}
              height={18}
              aria-hidden="true"
              className="shrink-0 text-text/80"
            />
          )}
          <input
            ref={inputRef}
            type="text"
            role="combobox"
            aria-expanded="true"
            aria-controls={listId}
            aria-autocomplete="list"
            aria-activedescendant={active ? optionId(active.key) : undefined}
            aria-label={
              mode === "projects"
                ? t("meetings.command.projectInput")
                : t("meetings.command.input")
            }
            placeholder={
              mode === "projects"
                ? t("meetings.command.projectPlaceholder")
                : t("meetings.command.placeholder")
            }
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setActiveKey(null);
            }}
            autoComplete="off"
            spellCheck={false}
            data-testid="command-input"
            className="h-12 min-w-0 flex-1 bg-transparent text-base text-text placeholder:text-text/70 focus:outline-none"
          />
          <kbd
            aria-hidden="true"
            className="shrink-0 rounded border border-mid-gray/40 px-1.5 py-0.5 font-sans text-xs text-text/80"
          >
            {t("meetings.command.esc")}
          </kbd>
        </div>
        <span
          role="status"
          aria-live="polite"
          data-testid="command-status"
          className="sr-only"
        >
          {status}
        </span>
        <div className="min-h-0 flex-1 overflow-y-auto py-1" ref={listRef}>
          {notice && (
            <p
              data-testid={`command-${notice.kind}`}
              className={`px-4 py-2 text-sm ${notice.kind === "error" ? "text-red-700 dark:text-red-300" : "text-text/80"}`}
            >
              {notice.text}
            </p>
          )}
          <div
            id={listId}
            role="listbox"
            aria-label={t("meetings.command.results")}
            aria-busy={results.status === "loading"}
            data-testid="command-list"
          >
            {sections.map((section) =>
              section.options.length === 0 ? null : (
                <div
                  key={section.id}
                  role="group"
                  aria-labelledby={`${baseId}-grp-${section.id}`}
                  data-testid={`command-group-${section.id}`}
                >
                  <div
                    id={`${baseId}-grp-${section.id}`}
                    role="presentation"
                    className="px-4 pb-1 pt-2 text-xs font-medium text-text/80"
                  >
                    {section.label}
                  </div>
                  {section.options.map((option) => {
                    const selected = option.key === active?.key;
                    const disabled =
                      option.kind === "action" && option.action.disabled;
                    // Treffer der vorigen Eingabe, bis die neue Antwort da ist: blass.
                    const stale =
                      option.kind === "meeting" &&
                      option.group !== "recent" &&
                      results.query !== text;
                    return (
                      <div
                        key={option.key}
                        id={optionId(option.key)}
                        role="option"
                        aria-selected={selected}
                        aria-disabled={disabled || undefined}
                        data-testid="command-option"
                        data-kind={option.kind}
                        data-key={option.key}
                        data-stale={stale || undefined}
                        onMouseDown={(event) => event.preventDefault()}
                        onMouseMove={() => {
                          if (!selected) setActiveKey(option.key);
                        }}
                        onClick={() => run(option)}
                        className={`mx-1.5 flex cursor-pointer items-start gap-3 rounded-md px-2.5 py-2 ${
                          selected ? "bg-logo-primary/15" : ""
                        } ${disabled ? "cursor-default opacity-70" : ""} ${
                          stale ? "opacity-60" : ""
                        }`}
                      >
                        {optionBody(option, selected)}
                      </div>
                    );
                  })}
                </div>
              ),
            )}
          </div>
        </div>
      </div>
    </div>,
    document.body,
  );
};

/** Such-Knopf neben dem Suchfeld der Liste: öffnet „Suche und Befehle“. */
export const CommandSearchButton: React.FC<{
  open: boolean;
  onOpen: () => void;
  field?: boolean;
}> = ({ open, onOpen, field = false }) => {
  const { t } = useTranslation();
  const keyLabel = useCommandKeyLabel();
  const label = t("meetings.command.trigger");
  return (
    <button
      type="button"
      onClick={onOpen}
      aria-label={label}
      title={`${label} (${keyLabel})`}
      aria-haspopup="dialog"
      aria-expanded={open}
      aria-keyshortcuts={COMMAND_KEY_ARIA}
      data-testid={COMMAND_TRIGGER_TESTID}
      className={`inline-flex h-8 ${field ? "w-full gap-2 border border-mid-gray/30 px-2" : "w-8"} shrink-0 cursor-pointer items-center justify-center rounded-md text-text/80 transition-colors hover:bg-mid-gray/15 hover:text-text ${FOCUS_RING} ${
        open ? "bg-logo-primary/15 text-text" : ""
      }`}
    >
      <Search width={16} height={16} aria-hidden="true" />
      {field && <><span className="min-w-0 flex-1 truncate text-start text-sm">{t("meetings.overview.search")}</span><kbd className="text-xs text-text/60">{keyLabel}</kbd></>}
    </button>
  );
};
