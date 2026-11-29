import React, {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { commands, events, type MeetingPromptPayload } from "@/bindings";
import { syncLanguageFromSettings } from "@/i18n";
import { useSettings } from "@/hooks/useSettings";
import { useFirmenrichtlinie } from "@/hooks/useFirmenrichtlinie";
import { Button } from "@/components/ui/Button";
import { ToggleSwitch } from "@/components/ui/ToggleSwitch";
import { MeetingChatNotice } from "@/components/settings/meetings/MeetingChatNotice";
import { BriefButton } from "@/components/settings/meetings/people/BriefButton";
import { translateStartError } from "@/components/settings/meetings/meetingErrors";
import { StartPanel } from "../components/planung/StartPanel";
import { PlanHinweis } from "./PlanHinweis";

type Step = "offer" | "consent" | "planstart";

/** Wie oft die Zeile „beginnt in … min“ nachgezogen wird. */
const TICK_MS = 15_000;

/** Minuten bis zum Beginn, aufgerundet; negativ = laeuft schon. */
export const minutesUntil = (startsAt: number, now: number): number =>
  Math.ceil((startsAt - now) / 60_000);

/**
 * Hinweisfenster fuer eine anstehende Besprechung (M5-P5b). Zustand 1 kuendigt
 * sie an und bietet die Aufnahme an, Zustand 2 holt die Einwilligung ein
 * (§ 201 StGB) - ohne Haekchen startet nichts. Das Fenster hat keinen Fokus;
 * bedient wird es mit der Maus.
 *
 * A8: Dasselbe gilt, wenn ein externer Agent (Claude Code, Codex, ein Skript) ueber die
 * Agentenbruecke um eine Aufnahme bittet (`payload.workflow.agent`): gleiche Zustaende, gleiches
 * Haekchen, nur der Wortlaut nennt den Agenten statt eines Ablaufs.
 *
 * B2: Bittet ein Ablauf der Automationen um die Aufnahme (`payload.workflow`),
 * zeigt dasselbe Fenster dieselben zwei Zustaende, entscheidet aber die
 * Freigabe des Ablaufs (`meetingPromptWorkflowDecide`) statt die Aufnahme
 * selbst zu starten: die Aufnahme beginnt erst, wenn der Ablauf danach
 * weiterlaeuft. Ohne Haekchen und Klick geschieht nichts.
 *
 * Der Inhalt liegt im Backend (`meeting_prompt_current`); ein Ereignis meldet
 * nur, dass es einen neuen gibt. So geht nichts verloren, wenn das Fenster
 * erst nach dem Ereignis fertig geladen ist.
 */
const MeetingPrompt: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, updateSetting } = useSettings();
  const [payload, setPayload] = useState<MeetingPromptPayload | null>(null);
  const [step, setStep] = useState<Step>("offer");
  const [agreed, setAgreed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const rootRef = useRef<HTMLDivElement>(null);
  const systemtonGesperrt = useFirmenrichtlinie().gesperrt("kein_systemton");
  const captureSystem =
    !systemtonGesperrt && (getSetting("meeting_capture_system") ?? true);

  const load = useCallback(async () => {
    const result = await commands.meetingPromptCurrent();
    const next = result ?? null;
    setPayload((previous) => {
      if (next?.prompt_id !== previous?.prompt_id) {
        setStep("offer");
        setAgreed(false);
        setError(null);
        setBusy(false);
      }
      return next;
    });
  }, []);

  useEffect(() => {
    void syncLanguageFromSettings();
    void load();
    const un = events.meetingPromptEvent.listen((e) => {
      if (e.payload.kind === "show") void load();
      else setPayload(null);
    });
    const timer = setInterval(() => setNow(Date.now()), TICK_MS);
    return () => {
      void un.then((f) => f());
      clearInterval(timer);
    };
  }, [load]);

  // Hoehe melden, sobald sich der Inhalt geaendert hat: erst danach zeigt das
  // Backend das Fenster (kein leeres Aufblitzen, keine falsche Groesse).
  useLayoutEffect(() => {
    if (!payload || !rootRef.current) return;
    void commands.meetingPromptReady(
      Math.ceil(rootRef.current.getBoundingClientRect().height),
    );
  }, [payload, step, error]);

  if (!payload) return <div ref={rootRef} />;

  const plan = (payload.plaene ?? [])[0] ?? null;
  const event = payload.event;
  const workflow = payload.workflow ?? null;
  // A8: derselbe Weg, anderer Wortlaut, wenn ein Agent um die Aufnahme bittet.
  const wk = workflow?.agent
    ? "meetings.prompt.agent"
    : "meetings.prompt.workflow";
  const title =
    event?.title ??
    workflow?.title ??
    payload.app_label ??
    t("meetings.prompt.noEvent");
  const minutes = event ? minutesUntil(event.starts_at, now) : null;

  const whenText = (): string | null => {
    if (minutes === null) return null;
    if (minutes > 0) return t("meetings.prompt.startsIn", { count: minutes });
    if (minutes === 0) return t("meetings.prompt.startsNow");
    return t("meetings.prompt.runningSince", { count: -minutes });
  };

  /** B2: die Bitte eines Ablaufs entscheiden (Ja nach dem Haekchen, Nein sofort). */
  const decideWorkflow = async (approve: boolean) => {
    if (busy || (approve && !agreed)) return; // ohne Haekchen kein Aufruf
    setBusy(true);
    setError(null);
    const result = await commands.meetingPromptWorkflowDecide(
      payload.prompt_id,
      approve,
      // Das Haekchen ist oben schon verlangt; das Backend verlangt es zusaetzlich.
      agreed,
    );
    setBusy(false);
    if (result.status === "error") {
      setError(translateStartError(result.error, t));
      // Nicht mehr offen (anderswo entschieden, abgelaufen): das Fenster hat nichts mehr zu tun.
      if (
        result.error.startsWith("consent_") &&
        result.error !== "consent_required"
      ) {
        setTimeout(() => setPayload(null), 2500);
      }
      return;
    }
    setPayload(null);
  };

  const start = async () => {
    if (workflow) return decideWorkflow(true);
    if (!agreed || busy) return; // ohne Haekchen kein Aufruf
    setBusy(true);
    setError(null);
    const result = await commands.meetingsStartFromEvent(
      event?.key ?? null,
      null,
      true,
      captureSystem,
      null,
      "prompt",
      // Das Hinweisfenster legt immer eine neue Besprechung an.
      null,
      // G2 (#497): das Hinweisfenster hat keinen Startdialog und damit keinen
      // Nachweis; bei Pflicht verweist die Meldung auf die Seite "Aufnahmen".
      null,
    );
    setBusy(false);
    if (result.status === "error") {
      setError(translateStartError(result.error, t));
      return;
    }
    setPayload(null);
  };

  const later = () => {
    void commands.meetingPromptDismiss(payload.prompt_id, "later");
  };

  const fertig = () => {
    void commands.meetingPromptDismiss(payload.prompt_id, "close");
    setPayload(null);
  };

  const join = () => {
    if (event) void commands.calendarOpenJoinUrl(event.key);
  };

  return (
    <div
      ref={rootRef}
      data-testid="meeting-prompt"
      data-step={step}
      className={
        "w-full box-border p-4 space-y-3 bg-background text-text border " +
        "border-mid-gray/30 select-none max-h-[560px] overflow-y-auto"
      }
    >
      {step === "offer" ? (
        <>
          <div className="space-y-0.5">
            {workflow && (
              <p
                className="text-xs font-semibold text-logo-primary"
                data-testid="prompt-workflow-title"
              >
                {t(`${wk}.title`)}
              </p>
            )}
            <p
              className="text-base font-semibold leading-snug break-words"
              data-testid="prompt-title"
            >
              {title}
            </p>
            <p className="text-sm text-text/70" data-testid="prompt-when">
              {[
                whenText(),
                payload.attendee_count > 0
                  ? t("meetings.prompt.attendees", {
                      count: payload.attendee_count,
                    })
                  : null,
              ]
                .filter(Boolean)
                .join(" · ")}
            </p>
            {workflow && (
              <p
                className="text-sm text-text/80 break-words"
                data-testid="prompt-workflow-intro"
              >
                {t(`${wk}.intro`, { name: workflow.name })}
              </p>
            )}
          </div>
          {plan && !workflow && (
            <PlanHinweis
              plaene={payload.plaene ?? []}
              teilnehmende={event?.attendees ?? []}
            />
          )}
          <div className="flex flex-wrap gap-2">
            <Button
              onClick={() => setStep(plan && !workflow ? "planstart" : "consent")}
              data-testid="prompt-start"
            >
              {t(workflow ? `${wk}.start` : "meetings.prompt.start")}
            </Button>
            {event?.join_url && (
              <Button
                variant="secondary"
                onClick={join}
                data-testid="prompt-join"
              >
                {t("meetings.prompt.join")}
              </Button>
            )}
            {event && (
              <BriefButton
                eventKey={event.key}
                onOpen={(info) => void commands.peopleBriefOpen(info.event_key)}
                testId="prompt-brief"
                size="md"
              />
            )}
            {workflow ? (
              <Button
                variant="ghost"
                onClick={() => void decideWorkflow(false)}
                disabled={busy}
                data-testid="prompt-decline"
              >
                {t(`${wk}.decline`)}
              </Button>
            ) : (
              <Button
                variant="ghost"
                onClick={later}
                data-testid="prompt-later"
              >
                {t("meetings.prompt.later")}
              </Button>
            )}
          </div>
          {error && workflow && (
            <p
              className="text-sm text-red-500"
              role="alert"
              data-testid="prompt-error"
            >
              {error}
            </p>
          )}
        </>
      ) : step === "consent" ? (
        <>
          <div className="space-y-1">
            <p className="text-base font-semibold">
              {t("meetings.consent.title")}
            </p>
            <p className="text-xs text-text/70 break-words">{title}</p>
          </div>
          <p className="text-sm text-text/80">{t("meetings.consent.body")}</p>
          <MeetingChatNotice testId="prompt" />
          <label className="flex items-start gap-2 text-sm cursor-pointer">
            <input
              type="checkbox"
              checked={agreed}
              onChange={(e) => setAgreed(e.target.checked)}
              className="mt-1 accent-logo-primary"
              data-testid="prompt-consent"
            />
            <span>{t("meetings.consent.confirm")}</span>
          </label>
          <ToggleSwitch
            checked={captureSystem}
            onChange={(value) =>
              void updateSetting("meeting_capture_system", value)
            }
            label={t("meetings.record.captureSystem")}
            description={
              systemtonGesperrt
                ? t("firmenrichtlinie.gesperrt.kein_systemton")
                : t("meetings.record.captureSystemHint")
            }
            descriptionMode={systemtonGesperrt ? "inline" : "tooltip"}
            disabled={systemtonGesperrt}
            testId="prompt-capture-system"
          />
          {error && (
            <p
              className="text-sm text-red-500"
              role="alert"
              data-testid="prompt-error"
            >
              {error}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            <Button
              onClick={() => void start()}
              disabled={!agreed || busy}
              data-testid="prompt-confirm"
            >
              {busy
                ? t("meetings.prompt.starting")
                : t(workflow ? `${wk}.confirm` : "meetings.prompt.confirm")}
            </Button>
            <Button
              variant="secondary"
              onClick={() => {
                setStep("offer");
                setAgreed(false);
                setError(null);
              }}
              disabled={busy}
              data-testid="prompt-back"
            >
              {t("meetings.prompt.back")}
            </Button>
          </div>
        </>
      ) : step === "planstart" && plan && !workflow ? (
        <StartPanel
          plan={plan.plan}
          eventKey={event?.key ?? null}
          teilnehmende={event?.attendees ?? []}
          captureSystem={captureSystem}
          onGestartet={fertig}
          onAbbrechen={() => setStep("offer")}
        />
      ) : null}
    </div>
  );
};

export default MeetingPrompt;
