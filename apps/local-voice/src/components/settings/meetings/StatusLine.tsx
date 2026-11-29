import React from "react";
import { useTranslation } from "react-i18next";
import { Lock, MessageSquare } from "lucide-react";
import type { Meeting } from "@/bindings";
import {
  ASK_KEY_ARIA,
  ASK_TRIGGER_TESTID,
  useAskKeyLabel,
} from "./ask/useAskFloat";

/** Dauer in ganzen Minuten (mindestens 1), wie die Datumsmarke im Kopf; `null` ohne Dauer. */
export const durationMinutes = (
  meeting: Pick<Meeting, "duration_ms" | "status">,
): number | null =>
  meeting.duration_ms !== null && meeting.status !== "recording"
    ? Math.max(1, Math.round(meeting.duration_ms / 60000))
    : null;

interface StatusLineProps {
  meeting: Meeting;
  /** Ist das schwebende Fragen-Feld offen? */
  askOpen: boolean;
  onAsk: () => void;
}

/**
 * lva#1025 (Y3): Statuszeile am Fuß der Arbeitsfläche einer geöffneten Aufnahme.
 * Links, wo die Daten liegen, die Dauer und der Hinweis auf KI-Texte; rechts „Fragen“
 * mit Tastenhinweis (Strg+J, macOS ⌘J). Bricht schmal um, statt zu überlaufen.
 */
export const StatusLine: React.FC<StatusLineProps> = ({
  meeting,
  askOpen,
  onAsk,
}) => {
  const { t } = useTranslation();
  const keyLabel = useAskKeyLabel();
  const minutes = durationMinutes(meeting);
  return (
    <div
      data-testid="rec-status-line"
      className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-t border-mid-gray/20 px-4 py-1.5 text-xs text-text/60"
    >
      <p className="flex min-w-0 flex-1 flex-wrap items-center gap-x-1.5 gap-y-0.5">
        <Lock
          width={12}
          height={12}
          aria-hidden="true"
          className="shrink-0 text-text/50"
        />
        <span data-testid="status-local">{t("meetings.statusLine.local")}</span>
        {minutes !== null && (
          <>
            <span aria-hidden="true">·</span>
            <span data-testid="status-duration" className="tabular-nums">
              {t("meetings.header.minutes", { count: minutes })}
            </span>
          </>
        )}
        <span aria-hidden="true">·</span>
        <span data-testid="status-ai-hint">
          {t("meetings.statusLine.aiHint")}
        </span>
      </p>
      <button
        type="button"
        data-testid={ASK_TRIGGER_TESTID}
        aria-haspopup="dialog"
        aria-expanded={askOpen}
        aria-keyshortcuts={ASK_KEY_ARIA}
        onClick={onAsk}
        className={`ms-auto inline-flex h-7 shrink-0 cursor-pointer items-center gap-1.5 rounded-md border px-2 text-[13px] font-semibold text-text transition-colors hover:bg-mid-gray/10 focus:outline-none focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-solid focus-visible:outline-logo-primary ${
          askOpen
            ? "border-logo-primary/60 bg-logo-primary/10"
            : "border-mid-gray/30"
        }`}
      >
        <MessageSquare width={14} height={14} aria-hidden="true" />
        {t("meetings.ask.button")}
        <kbd className="rounded border border-mid-gray/30 px-1 font-sans text-[11px] font-normal text-text/60">
          {keyLabel}
        </kbd>
      </button>
    </div>
  );
};
