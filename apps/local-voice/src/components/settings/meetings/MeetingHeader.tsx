import React, { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { CalendarDays, Check } from "lucide-react";
import type { Folder, Meeting } from "@/bindings";
import {
  isIndeterminate,
  percentOf,
  type LiveProgress,
} from "@/lib/meetingJobs";
import { formatMeetingDate } from "@/lib/meetingDate";
import type { QueuePlace } from "@/lib/meetingQueue";
import { aussehenVon, ordnerRueckfall } from "@/lib/projektAussehen";
import { ProjektSymbol } from "../../projekte/ProjektSymbol";
import { Input } from "../../ui/Input";
import { TabList, type TabListItem } from "../../ui/TabList";
import "./sheetTabs.css";
import { TooltipTrigger } from "../../ui/TooltipTrigger";
import { MARK, MARK_BUTTON, MARK_ICON } from "./headerMark";

const CHIP_SMALL =
  "inline-flex h-6 shrink-0 items-center gap-1 whitespace-nowrap rounded-full border border-mid-gray/30 px-2 text-xs text-text/80";

/**
 * "Fertig" ist der Normalfall und braucht keinen Hinweis: Kopf und Liste zeigen den
 * Status nur, solange die Aufnahme läuft, wartet oder verarbeitet wird, und wenn etwas
 * schiefging. Ein leerer Eintrag (`empty`) behält seinen Chip "Leer".
 */
export const isSettledStatus = (
  meeting: Pick<Meeting, "status"> & Partial<Pick<Meeting, "source">>,
  progress?: LiveProgress,
): boolean =>
  meeting.status === "ready" && !progress && meeting.source !== "empty";

/**
 * Status der Besprechung als Chip: Laufzustand der Aufnahme, Fortschritt der
 * Verarbeitung (P8a: Phase, kleiner Balken, Prozent), abgebrochen, fehlerhaft
 * oder fertig. Gleicher Baustein im Detailkopf und im Details-Dialog.
 */
export const StatusChip: React.FC<{
  meeting: Pick<Meeting, "status"> & Partial<Pick<Meeting, "source">>;
  progress?: LiveProgress;
  /** U7: Platz in der Import-Warteschlange (nur bei Status `queued`). */
  queue?: QueuePlace | null;
  /** lva#1023: als Marke im Kopf (30 px, Radius 6) statt als kleiner Chip. */
  mark?: boolean;
}> = ({ meeting, progress, queue, mark = false }) => {
  const { t } = useTranslation();
  const CHIP = mark ? MARK : CHIP_SMALL;
  if (meeting.status === "queued" && !progress) {
    return (
      <span
        className={`${CHIP} border-mid-gray/40 bg-mid-gray/10`}
        data-testid="status-chip"
        data-state="queued"
        data-position={queue?.position}
        title={
          queue?.reason ? t(`meetings.queue.reason.${queue.reason}`) : undefined
        }
      >
        <span className="truncate">
          {queue
            ? t("meetings.queue.place", {
                position: queue.position,
                total: queue.total,
              })
            : t("meetings.status.queued")}
        </span>
      </span>
    );
  }
  if (progress) {
    const percent = percentOf(progress);
    const indeterminate = isIndeterminate(progress);
    const paused = progress.state === "paused" || progress.state === "pausing";
    return (
      <span
        className={`${CHIP} border-logo-primary/60 bg-logo-primary/10`}
        data-testid="status-chip"
        data-state="processing"
      >
        <span className="truncate">
          {t(`meetings.progress.phase.${progress.phase}`)}
          {paused ? ` · ${t("meetings.progress.state.paused")}` : ""}
        </span>
        <span
          aria-hidden="true"
          className="h-1.5 w-8 shrink-0 overflow-hidden rounded-full bg-mid-gray/30"
        >
          <span
            className={`block h-full rounded-full bg-logo-primary ${
              indeterminate ? "w-full animate-pulse opacity-60" : ""
            }`}
            style={indeterminate ? undefined : { width: `${percent ?? 0}%` }}
          />
        </span>
        {!indeterminate && percent !== null && (
          <span className="tabular-nums">
            {t("meetings.progress.percent", { percent })}
          </span>
        )}
      </span>
    );
  }
  // G1: ein leerer Eintrag ist "fertig" und doch noch nichts: Leer.
  if (meeting.source === "empty" && meeting.status === "ready") {
    return (
      <span
        className={`${CHIP} border-dashed`}
        data-testid="status-chip"
        data-state="empty"
      >
        {t("meetings.empty.chip")}
      </span>
    );
  }
  const label = t(`meetings.status.${meeting.status}`, {
    defaultValue: meeting.status,
  });
  if (meeting.status === "recording") {
    return (
      <span
        className={`${CHIP} border-red-500/50 bg-red-500/10`}
        data-testid="status-chip"
        data-state="recording"
      >
        <span
          aria-hidden="true"
          className="h-2 w-2 animate-pulse rounded-full bg-red-500"
        />
        {label}
      </span>
    );
  }
  if (meeting.status === "ready") {
    return (
      <span
        className={`${CHIP} border-green-500/40 bg-green-500/15 text-emerald-700 dark:text-emerald-400`}
        data-testid="status-chip"
        data-state="ready"
      >
        <Check width={12} height={12} aria-hidden="true" />
        {label}
      </span>
    );
  }
  return (
    <span
      className={`${CHIP} ${
        meeting.status === "failed"
          ? "border-red-500/50 bg-red-500/15 font-medium text-red-500"
          : ""
      }`}
      data-testid="status-chip"
      data-state={meeting.status}
    >
      {label}
    </span>
  );
};

interface MeetingHeaderProps {
  meeting: Meeting;
  progress?: LiveProgress;
  /** G4: Marke "N Teilnehmende: ..." mit Popover (`ParticipantsPopover`). */
  participantsSlot: React.ReactNode;
  /** G5: Marke mit der Sprache des Transkripts (`LanguageChip`); fehlt: keine Marke. */
  languageSlot?: React.ReactNode;
  /** Die Projekte, in denen die Besprechung liegt (Namen in Anzeigereihenfolge). */
  projectNames: string[];
  /** Ordner zum ersten Namen: liefert Symbol und Farbe des Projekts. */
  projectFolder?: Folder;
  /** Neuer Titel; liefert eine Fehlermeldung oder `null` bei Erfolg. */
  onRename: (title: string) => Promise<string | null>;
  /** Erhöht sich, wenn das Menü "Umbenennen" wählt (oder F2 gedrückt wird). */
  renameNonce: number;
  /** U7: Platz in der Import-Warteschlange, solange die Besprechung wartet. */
  queue?: QueuePlace | null;
  /** Details-Dialog (Datum, Dauer, Quelle, Einwilligung …): Klick auf die Datumsmarke. */
  onOpenDetails: () => void;
  onOpenProjects: () => void;
  tabs: TabListItem<string>[];
  tab: string;
  onTab: (id: string) => void;
  tabsLabel: string;
  /** lva#1030: Symbole rechts im Reiterband (Suche im Transkript). */
  tabsEnd?: React.ReactNode;
  /** lva#1023: die Aktionen rechts neben dem Titel („Kopieren ▾“ und „Mehr“). */
  actions?: React.ReactNode;
  /** Mehrere Audiodateien: Marke "N Teile" (fehlt: keine Marke). */
  partsSlot?: React.ReactNode;
  /**
   * G1 (#70): der Titel steht beim Anzeigen gleich im Eingabefeld (ein eben
   * angelegter Eintrag). `onAutoEditStarted` meldet, dass es offen ist.
   */
  autoEdit?: boolean;
  onAutoEditStarted?: () => void;
}

/**
 * Kopf der Besprechung (lva#1023, „ruhiger Kopf“): großer Titel (per Klick oder F2
 * umbenennbar), rechts genau die Aktionen „Kopieren ▾“ und „Mehr“, darunter eine Zeile
 * Marken (Status nur, solange etwas läuft; Datum mit Dauer, Teilnehmende, Projekt,
 * Sprache, ggf. Teile), jede öffnet ihr Feld bzw. ihren Dialog. Darunter die Reiter. Die
 * Vorlage steht im Reiter Protokoll, alles Weitere im Details-Dialog und in den Menüs.
 */
export const MeetingHeader: React.FC<MeetingHeaderProps> = ({
  meeting,
  progress,
  queue,
  participantsSlot,
  languageSlot,
  projectNames,
  projectFolder,
  onRename,
  renameNonce,
  onOpenDetails,
  onOpenProjects,
  tabs,
  tab,
  onTab,
  tabsLabel,
  tabsEnd,
  actions,
  partsSlot,
  autoEdit = false,
  onAutoEditStarted,
}) => {
  const { t, i18n } = useTranslation();
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(meeting.title);
  const [error, setError] = useState<string | null>(null);
  const titleTip = `${useId()}-tip`;
  const dateTip = `${useId()}-tip`;
  const projectTip = `${useId()}-tip`;
  const inputRef = useRef<HTMLInputElement>(null);
  // Enter und Escape beenden das Feld, danach löst das Blur kein zweites Speichern aus.
  const finished = useRef(false);

  const startEdit = () => {
    finished.current = false;
    setDraft(meeting.title);
    setError(null);
    setEditing(true);
  };

  // Anfrage von außen (Menü, F2): nicht beim ersten Anzeigen.
  const lastNonce = useRef(renameNonce);
  useEffect(() => {
    if (renameNonce === lastNonce.current) return;
    lastNonce.current = renameNonce;
    startEdit();
  }, [renameNonce]);

  // Ein eben angelegter Eintrag: der Titel ist sofort umbenennbar.
  const autoEditRef = useRef(onAutoEditStarted);
  autoEditRef.current = onAutoEditStarted;
  useEffect(() => {
    if (!autoEdit) return;
    startEdit();
    autoEditRef.current?.();
    // Nur beim Anzeigen mit gesetzter Anfrage.
  }, [autoEdit]);

  useEffect(() => {
    if (!editing) return;
    inputRef.current?.focus();
    inputRef.current?.select();
  }, [editing]);

  const commit = async () => {
    if (finished.current) return;
    finished.current = true;
    const next = draft.trim();
    if (next === "" || next === meeting.title) {
      setEditing(false);
      setError(null);
      return;
    }
    const failure = await onRename(next);
    if (failure) {
      finished.current = false;
      setError(failure);
      return;
    }
    setEditing(false);
    setError(null);
  };

  const cancel = () => {
    finished.current = true;
    setEditing(false);
    setError(null);
  };

  const sourceFull = t(`meetings.meta.sourceKind.${meeting.source}`, {
    defaultValue: meeting.source,
  });
  const when = new Date((meeting.started_at ?? meeting.created_at) * 1000);
  const dateText = formatMeetingDate(when, i18n.language, "full");
  const showDuration =
    meeting.duration_ms !== null && meeting.status !== "recording";
  const durationText = showDuration
    ? t("meetings.header.minutes", {
        count: Math.max(1, Math.round((meeting.duration_ms ?? 0) / 60000)),
      })
    : null;

  return (
    <div
      data-testid="rec-detail-head"
      className="@container sticky top-0 z-10 -mx-4 bg-background px-4 pt-1"
    >
      <div className="flex items-start gap-2">
        {editing ? (
          <Input
            ref={inputRef}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void commit();
              if (e.key === "Escape") cancel();
            }}
            onBlur={() => void commit()}
            className="min-w-0 flex-1"
            aria-label={t("meetings.detail.titleLabel")}
            data-testid="meeting-title-input"
          />
        ) : (
          <TooltipTrigger
            tooltipId={titleTip}
            className="flex min-w-0 flex-1"
            content={
              <>
                <div className="text-sm font-semibold">
                  <strong>{t("meetings.header.renameName")}</strong>
                </div>
                <div className="text-xs text-text/70">
                  {t("meetings.header.renameHint")}
                </div>
              </>
            }
          >
            <h3 className="-ms-1 min-w-0 flex-1 text-2xl font-semibold leading-8 sm:text-[28px] sm:leading-9">
              <button
                type="button"
                data-testid="meeting-title"
                aria-describedby={titleTip}
                onClick={startEdit}
                onKeyDown={(e) => {
                  if (e.key === "F2") {
                    e.preventDefault();
                    startEdit();
                  }
                }}
                className="line-clamp-2 w-full cursor-text rounded-md px-1 text-start [overflow-wrap:anywhere] hover:bg-mid-gray/10 focus:outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-logo-primary"
              >
                {meeting.title}
              </button>
            </h3>
          </TooltipTrigger>
        )}
        {actions && (
          <div
            role="group"
            aria-label={t("meetings.actions.group")}
            data-testid="rec-detail-actions"
            className="flex shrink-0 items-center gap-1 pt-0.5"
          >
            {actions}
          </div>
        )}
      </div>
      {error && <p className="text-sm text-red-400">{error}</p>}

      <div
        role="group"
        aria-label={t("meetings.header.chips")}
        data-testid="rec-detail-chips"
        className="flex flex-wrap items-center gap-1.5 pt-1.5 pb-2 sm:gap-2 sm:pt-2 sm:pb-2.5"
      >
        {!isSettledStatus(meeting, progress) && (
          <StatusChip
            meeting={meeting}
            progress={progress}
            queue={queue}
            mark
          />
        )}
        <TooltipTrigger
          tooltipId={dateTip}
          className="inline-flex min-w-0 max-w-full shrink-0"
          content={
            <>
              <div className="text-sm font-semibold">
                <strong>{t("meetings.header.dateName")}</strong>
              </div>
              <div className="text-xs text-text/70">
                {t("meetings.header.dateHint", { source: sourceFull })}
              </div>
            </>
          }
        >
          <button
            type="button"
            onClick={onOpenDetails}
            aria-describedby={dateTip}
            aria-haspopup="dialog"
            data-testid="date-chip"
            data-source={meeting.source}
            className={`${MARK_BUTTON} min-w-0 max-w-full tabular-nums`}
          >
            <CalendarDays
              width={MARK_ICON}
              height={MARK_ICON}
              aria-hidden="true"
              className="shrink-0 text-text/70"
            />
            <span className="truncate">{dateText}</span>
            {durationText && (
              <>
                <span aria-hidden="true" className="text-text/40">
                  ·
                </span>
                <span className="text-text/70" data-testid="duration-chip">
                  {durationText}
                </span>
              </>
            )}
          </button>
        </TooltipTrigger>
        {participantsSlot}
        {projectNames.length > 0 && (
          <TooltipTrigger
            tooltipId={projectTip}
            className="inline-flex min-w-0 max-w-full shrink"
            content={
              <>
                <div className="text-sm font-semibold">
                  <strong>{projectNames.join(", ")}</strong>
                </div>
                <div className="text-xs text-text/70">
                  {t("meetings.header.projectHint")}
                </div>
              </>
            }
          >
            <button
              type="button"
              onClick={onOpenProjects}
              aria-describedby={projectTip}
              aria-haspopup="dialog"
              data-testid="project-chip"
              className={`${MARK_BUTTON} min-w-0 max-w-full shrink`}
            >
              {projectFolder && (
                <ProjektSymbol
                  id={projectFolder.projekt_id || projectFolder.id}
                  aussehen={aussehenVon(projectFolder)}
                  farbeRueckfall={ordnerRueckfall(projectFolder)}
                  size={MARK_ICON}
                />
              )}
              <span className="min-w-0 truncate">{projectNames[0]}</span>
              {projectNames.length > 1 && (
                <span className="shrink-0 text-text/60">
                  {t("meetings.header.projectMore", {
                    count: projectNames.length - 1,
                  })}
                </span>
              )}
            </button>
          </TooltipTrigger>
        )}
        {languageSlot}
        {partsSlot}
      </div>

      {/* Die Unterlinie gehört zu den Reitern und läuft unter den Symbolen weiter; die
          Symbole sind nicht höher als die Reiter (das Band behält seine Höhe). */}
      <div className="flex min-w-0 flex-wrap">
        <TabList
          compact
          tabs={tabs}
          value={tab}
          onChange={onTab}
          ariaLabel={tabsLabel}
          className="meeting-sheet-tabs min-w-0 flex-1 overflow-x-auto border-b border-mid-gray/20"
        />
        {tabsEnd && (
          <div
            data-testid="rec-tabs-end"
            className="flex shrink-0 items-center gap-1 border-b border-mid-gray/20 ps-2"
          >
            {tabsEnd}
          </div>
        )}
      </div>
    </div>
  );
};
