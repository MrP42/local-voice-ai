import React, { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  ArrowUpToLine,
  ListOrdered,
  Pause,
  Play,
  Square,
  X,
} from "lucide-react";
import { commands, type QueueSnapshot } from "@/bindings";
import { useNow } from "@/hooks/useMeetingJobs";
import {
  countsAudio,
  formatClock,
  isIndeterminate,
  liveElapsedMs,
  percentOf,
  type LiveProgress,
} from "@/lib/meetingJobs";
import type { QueuePlace } from "@/lib/meetingQueue";
import { Button } from "../../ui/Button";
import { Bar, JobStopDialog, useEtaLabel, useJobControls } from "./JobProgress";
import {
  useQueueControls,
  useQueuePlaceText,
  useQueueReasonText,
} from "./QueueStatus";

/** Titel der wartenden Besprechungen (eine Abfrage seitenweise, keine je Eintrag). */
const loadTitles = async (ids: string[]): Promise<Record<string, string>> => {
  const wanted = new Set(ids);
  const titles: Record<string, string> = {};
  const PAGE = 200;
  for (let offset = 0; offset < 50 * PAGE && wanted.size > 0; offset += PAGE) {
    const result = await commands.meetingsList(offset, PAGE);
    if (result.status !== "ok") break;
    const page = result.data ?? [];
    for (const meeting of page) {
      if (!wanted.has(meeting.id)) continue;
      titles[meeting.id] = meeting.title;
      wanted.delete(meeting.id);
    }
    if (page.length < PAGE) break;
  }
  return titles;
};

/** Phase, Balken, Prozent, Restdauer und Pause/Stopp des laufenden Auftrags. */
const RunningPart: React.FC<{
  progress: LiveProgress;
  heldForRecording: boolean;
}> = ({ progress, heldForRecording }) => {
  const { t } = useTranslation();
  const now = useNow(progress.state !== "paused");
  const eta = useEtaLabel(progress, now);
  const percent = percentOf(progress);
  const indeterminate = isIndeterminate(progress);
  // lva#1024: die Mengen- und Laufzeitangabe der entfallenen Bedienspalte
  // bleibt an der Phase lesbar, ohne eine zweite Fortschrittskarte zu oeffnen.
  const amount = progress.total > 0
    ? countsAudio(progress)
      ? t(progress.phase === "slides" ? "meetings.progress.videoOf" : "meetings.progress.audioOf", {
          done: formatClock(progress.done), total: formatClock(progress.total),
        })
      : t("meetings.progress.stepsOf", { done: progress.done, total: progress.total })
    : null;
  const detail = [amount, t("meetings.progress.elapsed", {
    time: formatClock(liveElapsedMs(progress, now)),
  })].filter(Boolean).join(" · ");
  const [confirmStop, setConfirmStop] = useState(false);
  const { busy, error, holding, stopping, pauseDisabled, togglePause, stop } =
    useJobControls(progress);
  const stateText =
    progress.state === "running"
      ? null
      : heldForRecording && holding
        ? t("meetings.queue.heldForRecording")
        : t(`meetings.progress.state.${progress.state}`);

  return (
    <>
      <span
        className="max-w-full truncate font-medium text-text/90"
        data-testid="progress-line-phase"
        title={detail}
        aria-description={detail}
      >
        {t(`meetings.progress.phase.${progress.phase}`)}
        {stateText && (
          <span className="font-normal text-text/60">
            {" · "}
            <span data-testid="progress-line-state">{stateText}</span>
          </span>
        )}
      </span>
      <span data-testid="progress-line-detail" className="text-text/60">{detail}</span>
      <div className="w-24 shrink-0 sm:w-32">
        <Bar progress={progress} thin />
      </div>
      {!indeterminate && percent !== null && (
        <span className="tabular-nums" data-testid="progress-line-percent">
          {t("meetings.progress.percent", { percent })}
        </span>
      )}
      {eta && (
        <span
          className="tabular-nums text-text/60"
          data-testid="progress-line-eta"
        >
          {eta}
        </span>
      )}
      <span className="flex items-center gap-1">
        <Button
          type="button"
          size="sm"
          variant="ghost"
          data-testid={holding ? "progress-line-resume" : "progress-line-pause"}
          disabled={pauseDisabled}
          title={
            !holding && !progress.pausable && !stopping
              ? t("meetings.progress.notPausable")
              : undefined
          }
          icon={
            holding ? (
              <Play width={14} height={14} aria-hidden="true" />
            ) : (
              <Pause width={14} height={14} aria-hidden="true" />
            )
          }
          onClick={togglePause}
        >
          {holding
            ? t("meetings.progress.resume")
            : t("meetings.progress.pause")}
        </Button>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          data-testid="progress-line-stop"
          disabled={busy || stopping}
          icon={
            <Square
              width={14}
              height={14}
              aria-hidden="true"
              className="text-red-500"
            />
          }
          onClick={() => setConfirmStop(true)}
        >
          {t("meetings.progress.stop")}
        </Button>
      </span>
      {error && (
        <span role="alert" data-testid="progress-line-error" className="basis-full text-red-500">
          {error}
        </span>
      )}
      <JobStopDialog
        open={confirmStop}
        onOpenChange={setConfirmStop}
        phase={progress.phase}
        onConfirm={stop}
      />
    </>
  );
};

/** Die Liste der wartenden Dateien mit „Vorziehen“ und „Entfernen“. */
const QueueList: React.FC<{
  id: string;
  waiting: string[];
  currentId: string;
  onClose: () => void;
}> = ({ id, waiting, currentId, onClose }) => {
  const { t } = useTranslation();
  const { busy, error, toFront, remove } = useQueueControls();
  const [titles, setTitles] = useState<Record<string, string>>({});
  const key = waiting.join("|");
  useEffect(() => {
    let cancelled = false;
    void loadTitles(waiting).then((found) => {
      if (!cancelled) setTitles(found);
    });
    return () => {
      cancelled = true;
    };
    // Nur bei einer neuen Liste neu lesen.
  }, [key]);

  return (
    <div
      id={id}
      role="region"
      aria-label={t("meetings.progressLine.queueList")}
      data-testid="progress-line-queue-list"
      className="basis-full"
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        onClose();
      }}
    >
      <ol className="mt-1 max-h-40 divide-y overflow-y-auto divide-mid-gray/15 rounded-md border border-mid-gray/20">
        {waiting.map((meetingId, index) => {
          const title =
            titles[meetingId] ?? t("meetings.progressLine.unknownTitle");
          return (
            <li
              key={meetingId}
              data-testid="progress-line-queue-item"
              data-meeting-id={meetingId}
              className="flex flex-wrap items-center gap-x-2 gap-y-1 px-2 py-1"
            >
              <span className="w-5 shrink-0 tabular-nums text-text/50">
                {index + 1}.
              </span>
              <span
                className={`min-w-0 flex-1 truncate ${
                  meetingId === currentId
                    ? "font-semibold text-text"
                    : "text-text/80"
                }`}
              >
                {title}
              </span>
              <span className="flex shrink-0 items-center gap-1">
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  data-testid="progress-line-queue-front"
                  aria-label={t("meetings.progressLine.toFrontNamed", {
                    title,
                  })}
                  disabled={busy || index === 0}
                  icon={
                    <ArrowUpToLine width={14} height={14} aria-hidden="true" />
                  }
                  onClick={() => toFront(meetingId)}
                >
                  {t("meetings.progressLine.toFront")}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  data-testid="progress-line-queue-remove"
                  aria-label={t("meetings.progressLine.removeNamed", { title })}
                  disabled={busy}
                  icon={
                    <X
                      width={14}
                      height={14}
                      aria-hidden="true"
                      className="text-red-500"
                    />
                  }
                  onClick={() => remove(meetingId)}
                >
                  {t("meetings.progressLine.remove")}
                </Button>
              </span>
            </li>
          );
        })}
      </ol>
      {error && (
        <p role="alert" className="mt-1 text-red-500">
          {error}
        </p>
      )}
    </div>
  );
};

interface ProgressLineProps {
  meetingId: string;
  /** Laufende Verarbeitung dieser Besprechung (P8a). */
  progress?: LiveProgress;
  /** Platz dieser Besprechung in der Warteschlange (nur bei Status `queued`). */
  place: QueuePlace | null;
  /** Der laufende Import wurde wegen einer Aufnahme angehalten. */
  heldForRecording: boolean;
  queue: QueueSnapshot | null;
}

/**
 * lva#1025 (Y3): eine Zeile unter dem Reiterband, nur solange etwas läuft oder
 * wartet. Links der Fortschritt dieser Besprechung mit „Pausieren“/„Fortsetzen“ und
 * „Stoppen“ (bzw. ihr Platz in der Schlange), rechts „Warteschlange (n)“, das die
 * wartenden Dateien mit „Vorziehen“ und „Entfernen“ aufklappt. Alle Knöpfe rufen
 * dieselben Befehle wie die Bedienspalte; beide lesen denselben Backend-Stand.
 */
export const ProgressLine: React.FC<ProgressLineProps> = ({
  meetingId,
  progress,
  place,
  heldForRecording,
  queue,
}) => {
  const { t } = useTranslation();
  const placeText = useQueuePlaceText();
  const reasonText = useQueueReasonText();
  const waiting = queue?.waiting ?? [];
  const [listOpen, setListOpen] = useState(false);
  const listId = `${useId()}-queue`;
  const toggleRef = useRef<HTMLButtonElement>(null);

  // Leere Schlange: die Liste klappt von selbst zu.
  useEffect(() => {
    if (waiting.length === 0) setListOpen(false);
  }, [waiting.length]);

  if (!progress && !place && waiting.length === 0) return null;

  const reason = place ? reasonText(place) : null;
  return (
    <div
      data-testid="progress-line"
      data-phase={progress?.phase}
      data-state={progress?.state ?? (place ? "queued" : "idle")}
      role="group"
      aria-label={t("meetings.progressLine.label")}
      className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-mid-gray/20 py-1.5 text-xs text-text/70"
    >
      {progress ? (
        <RunningPart progress={progress} heldForRecording={heldForRecording} />
      ) : place ? (
        <span data-testid="progress-line-place" className="min-w-0 break-words">
          <span className="font-medium text-text/90">{placeText(place)}</span>
          <span className="text-text/60">
            {" · "}
            {reason ?? t("meetings.queue.startsSoon")}
          </span>
        </span>
      ) : null}
      <span className="flex-1" />
      {waiting.length > 0 && (
        <Button
          ref={toggleRef}
          type="button"
          size="sm"
          variant="ghost"
          data-testid="progress-line-queue"
          aria-expanded={listOpen}
          aria-controls={listOpen ? listId : undefined}
          icon={<ListOrdered width={14} height={14} aria-hidden="true" />}
          onClick={() => setListOpen((open) => !open)}
        >
          {t("meetings.progressLine.queue", { count: waiting.length })}
        </Button>
      )}
      {listOpen && waiting.length > 0 && (
        <QueueList
          id={listId}
          waiting={waiting}
          currentId={meetingId}
          onClose={() => {
            setListOpen(false);
            toggleRef.current?.focus();
          }}
        />
      )}
    </div>
  );
};
