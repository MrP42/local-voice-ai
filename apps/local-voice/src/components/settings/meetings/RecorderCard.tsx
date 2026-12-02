import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { AlertTriangle, Mic, Pause, Play, Square } from "lucide-react";
import {
  commands,
  events,
  type CalEvent,
  type Folder,
  type HealthState,
  type Meeting,
} from "@/bindings";
import { useSettings } from "../../../hooks/useSettings";
import { usePersistentState } from "../../../hooks/usePersistentState";
import { notifyMeetingsChanged } from "@/lib/meetingsBus";
import { Button } from "../../ui/Button";
import { openSettingsTab } from "@/lib/openSettingsTab";
import { IconAction } from "../../ui/IconAction";
import { Alert } from "../../ui/Alert";
import { translateMeetingError } from "./meetingErrors";
import { ParticipantNoticeButton } from "./ParticipantNotice";
import { MeetingImportAction } from "./MeetingImportAction";
import { PrepCard } from "./people/PrepCard";
import { YoutubeLinkAction } from "./youtube/YoutubeLinkAction";
import { NO_PROJECT, StartRecordingDialog } from "./StartRecordingDialog";
import { flushAllNotes } from "./notes/useNotesAutosave";
import { useStartDialogRequest } from "./emptyEntry";
import { RecordingCapsule } from "./RecordingCapsule";
import { RecordingOptions } from "./RecordingOptions";
import {
  getSelectedProject,
  setSelectedProject,
  useSelectedProject,
} from "./projects/selectedProject";
import {
  ALL_PROJECTS,
  NO_PROJECT as NO_PROJECT_VIEW,
} from "./projects/projectModel";
import {
  subscribeStartRequest,
  takeStartRequest,
} from "@/lib/recordingStartRequest";

type Phase = "idle" | "recording" | "paused";

/** Stand der KI-Notizen, die nach dem Stopp automatisch entstehen (M1-P1f). */
type AutoNotes =
  | { kind: "running"; step: number; total: number }
  | { kind: "done" }
  | { kind: "failed"; code: string };

/** Codes von `MeetingNotesEvent::Failed`, fuer die es einen eigenen Text gibt. */
const AUTO_NOTES_CODES = new Set([
  "no_provider",
  "no_model",
  "memory_low",
  "recording_active",
  "enhance_busy",
  "no_transcript",
  "llm_failed",
]);

/**
 * Warnungen des Ausfallwaechters (M2-P2e). Je Kanal steht hoechstens EINE
 * Bedingung (`conditions`); `recovered` nimmt sie zurueck. `vad_unavailable`
 * und `loopback_died` bleiben stehen, bis die Aufnahme endet.
 */
type Condition = "no_data" | "digital_zero" | "silent" | "clipping";

/** Backend-Codes, die als gelber Hinweis erscheinen und keinen Fehler darstellen (lva#665). */
const NOTICE_CODES: ReadonlySet<string> = new Set(["meeting_model_fallback"]);
type HealthView = {
  conditions: Partial<Record<number, Condition | "queue_overflow">>;
  sticky: Partial<Record<number, "vad_unavailable" | "loopback_died">>;
};
const NO_HEALTH: HealthView = { conditions: {}, sticky: {} };

const applyHealth = (
  view: HealthView,
  channel: number,
  state: HealthState,
): HealthView => {
  if (state === "recovered") {
    if (view.conditions[channel] === undefined) return view;
    const conditions = { ...view.conditions };
    delete conditions[channel];
    return { ...view, conditions };
  }
  if (state === "vad_unavailable" || state === "loopback_died") {
    return { ...view, sticky: { ...view.sticky, [channel]: state } };
  }
  return { ...view, conditions: { ...view.conditions, [channel]: state } };
};

/** Zwei schmale Pegelbalken (oben Mikrofon, unten Gegenseite) fuer die Aufnahmezeile. */
const MiniLevels: React.FC<{
  mic: number;
  system: number;
  showSystem: boolean;
  title: string;
}> = ({ mic, system, showSystem, title }) => {
  const bar = (value: number) => (
    <div className="h-1.5 w-full overflow-hidden rounded-full bg-mid-gray/20">
      <div
        className="h-full rounded-full bg-logo-primary"
        style={{
          width: `${Math.min(100, Math.max(0, value * 100))}%`,
          transition: "width 80ms linear",
        }}
      />
    </div>
  );
  return (
    <div
      className="flex w-14 shrink-0 flex-col gap-1"
      role="img"
      aria-label={title}
      title={title}
      data-testid="rec-levels"
    >
      {bar(mic)}
      {showSystem && bar(system)}
    </div>
  );
};

const formatClock = (ms: number) => {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const sec = total % 60;
  const mm = h > 0 ? String(m).padStart(2, "0") : String(m);
  const ss = String(sec).padStart(2, "0");
  return h > 0 ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
};

/** Termin, dem die naechste Aufnahme gehoert (M5-P5b). `auto` = Titelvorschlag, `prompt` = Terminkarte. */
type EventChoice = { event: CalEvent; mode: "auto" | "prompt" };

const CALENDAR_REFRESH_MS = 60_000;

interface RecorderCardProps {
  /** Die Aufnahme laeuft: die neue Besprechung wird zur gewaehlten. */
  onStarted?: (meeting: Meeting) => void;
  /** Der eine Importweg (Symbol "Datei importieren"). */
  importApi: { busy: boolean; pick: () => void };
  /**
   * G1 (#70): ein gewaehlter LEERER Eintrag. Dann nimmt die Aufnahme in ihm auf
   * (Titel, Projekte und Notizen bleiben) statt eine neue Besprechung anzulegen.
   */
  target?: Meeting | null;
}

export const RecorderCard: React.FC<RecorderCardProps> = ({
  onStarted,
  importApi,
  target = null,
}) => {
  const { t } = useTranslation();
  // Der Ereignis-Listener unten lebt ueber den Sprachwechsel hinweg (Abhaengigkeiten
  // `[]`): ein `t` aus dem ersten Render waere fuer immer in der alten Sprache
  // (#15). Die Referenz zeigt immer auf das aktuelle `t`.
  const tRef = useRef(t);
  tRef.current = t;
  const { getSetting, updateSetting } = useSettings();
  const [title, setTitle] = useState("");
  // Vorgabe und letzte Wahl liegen in den Einstellungen (`meeting_capture_system`,
  // Standard an): das Haekchen ist kein eigener UI-Zustand mehr.
  const captureSetting = getSetting("meeting_capture_system") ?? true;
  // Womit die laufende Aufnahme gestartet wurde; ohne Wert (Seite mitten in
  // einer Aufnahme geoeffnet) gilt die Einstellung.
  const [startedWithSystem, setStartedWithSystem] = useState<boolean | null>(
    null,
  );
  // M3-P3c: mehrere Personen am Mikrofon (Raum): je Besprechung, nicht gemerkt.
  const [diarizeMic, setDiarizeMic] = useState(false);
  // Vorlage fuer die naechste Besprechung: bis der Nutzer waehlt, gilt die
  // Standardvorlage aus den Einstellungen (`null` = Standardvorlage).
  const defaultTemplate = getSetting("meeting_default_template_id") ?? null;
  const [templateChoice, setTemplateChoice] = useState<string | null>(null);
  const templateId = templateChoice ?? defaultTemplate;
  const [phase, setPhase] = useState<Phase>("idle");
  const [consentOpen, setConsentOpen] = useState(false);
  const [micLevel, setMicLevel] = useState(0);
  const [systemLevel, setSystemLevel] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [notesWarning, setNotesWarning] = useState(false);
  // lva#863: Speicherhinweis getrennt halten, damit seine Ruecknahme keinen anderen Fehler loescht.
  const [storeNotice, setStoreNotice] = useState<string | null>(null);
  const [storeLoss, setStoreLoss] = useState<{
    meetingId: string;
    message: string;
  } | null>(null);
  const [busy, setBusy] = useState(false);
  // lva#665: Hinweis (kein Fehler) beim Start, z. B. „Besprechungsmodell fehlt“: gelb, ohne die
  // Aufnahme als beendet zu behandeln.
  const [startNotice, setStartNotice] = useState<string | null>(null);
  // Startdialog: Projekt (zuletzt gewaehlt, bleibt ueber Neustarts) und
  // Aufnahmedauer der laufenden Aufnahme.
  const [projects, setProjects] = useState<Folder[]>([]);
  const [projectChoice, setProjectChoice] = usePersistentState<string>(
    "meetings.startProject",
    NO_PROJECT,
  );
  const [elapsedMs, setElapsedMs] = useState(0);
  const [autoNotes, setAutoNotes] = useState<AutoNotes | null>(null);
  const [health, setHealth] = useState<HealthView>(NO_HEALTH);
  const noticesRef = useRef<HTMLDivElement>(null);
  // Kalender (M5-P5b): Vorschlag aus laufendem/naechstem Termin (+-15 min) und
  // gewaehlter Termin. Die Liste der Termine steht links ("Als Naechstes").
  const [suggestion, setSuggestion] = useState<CalEvent | null>(null);
  const [eventChoice, setEventChoice] = useState<EventChoice | null>(null);
  const [suggestionCleared, setSuggestionCleared] = useState(false);
  // Das links gewaehlte Projekt belegt den Startdialog vor.
  const selectedProject = useSelectedProject();
  const selectedProjectRef = useRef(selectedProject.projectId);
  selectedProjectRef.current = selectedProject.projectId;
  // G1: der leere Eintrag, in den die naechste Aufnahme geht.
  const targetRef = useRef(target);
  targetRef.current = target;
  // Der Titel, den der Dialog zuletzt aus dem Eintrag uebernommen hat: so
  // erkennt man spaeter, ob der Nutzer ihn selbst geaendert hat.
  const targetTitleSeen = useRef<string | null>(null);
  // Termine, zu denen schon aufgenommen wurde: kein zweiter Vorschlag.
  const usedEventKeys = useRef(new Set<string>());
  // Besprechung, deren automatische KI-Notizen die Statuszeile zeigt.
  const notesMeetingRef = useRef<string | null>(null);
  // Die Besprechung, die gerade aufgenommen wird: nur ihr Ende beendet die
  // Aufnahme. Ein Import, der waehrend der Aufnahme fertig wird, meldet auch
  // "processing" und "ready" - das darf die Karte nicht auf "bereit" stellen.
  const recordingIdRef = useRef<string | null>(null);

  useEffect(() => {
    commands.meetingsIsRecording().then((r) => {
      if (r.status === "ok" && r.data) setPhase("recording");
    });
    // Seite mitten in einer Aufnahme geoeffnet: die Uhr startet bei der Position.
    void commands.meetingsRecordingPosition().then((r) => {
      if (r.status === "ok" && r.data) {
        recordingIdRef.current = recordingIdRef.current ?? r.data.meeting_id;
        setElapsedMs((prev) => Math.max(prev, r.data!.position_ms));
      }
    });

    const un = events.meetingEvent.listen((e) => {
      const payload = e.payload;
      if (payload.kind === "state") {
        if (payload.status === "recording" || payload.status === "paused") {
          setStoreLoss((loss) => (loss?.meetingId === payload.meeting_id ? loss : null));
          recordingIdRef.current = payload.meeting_id;
          notesMeetingRef.current = payload.meeting_id;
          setPhase(payload.paused ? "paused" : "recording");
        } else {
          if (
            recordingIdRef.current !== null &&
            payload.meeting_id !== recordingIdRef.current
          ) {
            return;
          }
          recordingIdRef.current = null;
          setStoreNotice((id) => (id === payload.meeting_id ? null : id));
          setPhase("idle");
          if (payload.status === "processing") {
            // Ende der Aufnahme: ab jetzt gehoert die Statuszeile dieser Besprechung.
            notesMeetingRef.current = payload.meeting_id;
            setAutoNotes(null);
          }
        }
      } else if (payload.kind === "segments") {
        setStoreNotice((id) => (id === payload.meeting_id ? null : id));
      } else if (payload.kind === "levels") {
        setMicLevel(payload.mic);
        setSystemLevel(payload.system);
      } else if (payload.kind === "error") {
        if (payload.message === "delta_store_failed") {
          if (recordingIdRef.current !== null && payload.meeting_id !== recordingIdRef.current) return;
          setStoreNotice(payload.meeting_id);
          return;
        }
        if (payload.message.startsWith("delta_store_lost:")) {
          const meetingId = recordingIdRef.current ?? notesMeetingRef.current;
          if (meetingId !== null && payload.meeting_id !== meetingId) return;
          setStoreNotice((id) => (id === payload.meeting_id ? null : id));
          setStoreLoss({ meetingId: payload.meeting_id, message: payload.message });
          return;
        }
        if (payload.message.split(":")[0].trim() === "nur_notizen") {
          setStoreNotice((id) => (id === payload.meeting_id ? null : id));
        }
        if (NOTICE_CODES.has(payload.message)) {
          // Hinweis statt Fehler: der Start laeuft weiter (kein setBusy, keine rote Karte).
          setStartNotice(translateMeetingError(payload.message, tRef.current));
          return;
        }
        setError(translateMeetingError(payload.message, tRef.current));
        setBusy(false);
      } else if (payload.kind === "health") {
        if (payload.meeting_id !== recordingIdRef.current) return;
        setHealth((v) => applyHealth(v, payload.channel, payload.state));
      }
    });
    const unNotes = events.meetingNotesEvent.listen((e) => {
      const payload = e.payload;
      if (payload.meeting_id !== notesMeetingRef.current) return;
      if (payload.kind === "progress") {
        setAutoNotes({
          kind: "running",
          step: payload.step,
          total: payload.total,
        });
      } else if (payload.kind === "done") {
        setAutoNotes({ kind: "done" });
      } else {
        setAutoNotes({ kind: "failed", code: payload.code });
      }
    });
    return () => {
      un.then((f) => f());
      unNotes.then((f) => f());
    };
  }, []);

  // Uhr: zaehlt nur, solange aufgenommen wird (Pause haelt sie an).
  useEffect(() => {
    if (phase !== "recording") return;
    let last = Date.now();
    const timer = setInterval(() => {
      const now = Date.now();
      setElapsedMs((prev) => prev + (now - last));
      last = now;
    }, 500);
    return () => clearInterval(timer);
  }, [phase]);

  const idle = phase === "idle";
  useEffect(() => {
    if (!idle) return;
    let cancelled = false;
    const refresh = async () => {
      const near = await commands.calendarSuggestEvent();
      if (cancelled) return;
      if (near.status === "ok") setSuggestion(near.data ?? null);
    };
    void refresh();
    const timer = setInterval(() => void refresh(), CALENDAR_REFRESH_MS);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [idle]);

  // Titelvorschlag: nur solange der Nutzer nichts eingegeben und den Bezug
  // nicht selbst geloest hat.
  useEffect(() => {
    // In einen leeren Eintrag gilt dessen Titel, kein Terminvorschlag.
    if (target) return;
    if (!suggestion || suggestionCleared || eventChoice || title !== "") return;
    if (usedEventKeys.current.has(suggestion.key)) return;
    setEventChoice({ event: suggestion, mode: "auto" });
    setTitle(suggestion.title);
  }, [suggestion, suggestionCleared, eventChoice, title, target]);

  const openConsent = () => {
    setError(null);
    // G1: der Dialog zeigt den Titel des Eintrags (der Nutzer kann ihn aendern);
    // nur ein selbst eingegebener Titel bleibt stehen.
    const entry = targetRef.current;
    if (entry && !eventChoice) {
      if (title.trim() === "" || title === targetTitleSeen.current) {
        setTitle(entry.title);
      }
      targetTitleSeen.current = entry.title;
    }
    setConsentOpen(true);
    void commands.meetingFoldersList().then((result) => {
      if (result.status !== "ok") return;
      const list = result.data ?? [];
      setProjects(list);
      // Vorbelegung: das links gewaehlte Projekt, sonst das zuletzt genutzte.
      const preset = selectedProjectRef.current;
      if (preset && list.some((f) => f.id === preset)) setProjectChoice(preset);
    });
  };

  const confirmStart = async (noticeToken: string | null) => {
    setBusy(true);
    setError(null);
    setStartNotice(null);
    const typed = title.trim();
    // G1: ein leerer Eintrag als Ziel (Notizen und Projekte bleiben dort).
    const targetId = targetRef.current?.id ?? null;
    const result = eventChoice
      ? await commands.meetingsStartFromEvent(
          eventChoice.event.key,
          null,
          true,
          captureSetting,
          // Nur ein anderer Titel als der des Termins ist eine Eingabe.
          typed && typed !== eventChoice.event.title ? typed : null,
          eventChoice.mode,
          targetId,
          noticeToken,
        )
      : await commands.meetingsStart(
          // Ohne Eingabe der Standardtitel, nicht der Platzhaltertext des Feldes
          // ("Titel der Besprechung" waere sonst der Name der Besprechung).
          typed || t("meetings.empty.defaultTitle"),
          true,
          captureSetting,
          targetId,
          noticeToken,
        );
    setBusy(false);
    setConsentOpen(false);
    if (result.status === "error") {
      setError(translateMeetingError(result.error, t));
      return;
    }
    recordingIdRef.current = result.data.id;
    setStartedWithSystem(captureSetting);
    setElapsedMs(0);
    // Ein Eintrag liegt schon in seinen Projekten: der Dialog ordnet nichts zu.
    const placed =
      targetId === null && projects.some((p) => p.id === projectChoice);
    if (placed) {
      void commands
        .meetingsSetFolders(result.data.id, [projectChoice])
        .then(() => notifyMeetingsChanged());
    }
    // Die Liste links soll die laufende Aufnahme zeigen: wer in "Alle
    // Aufnahmen" steht, bleibt dort; sonst folgt die Liste dem Ziel.
    const view = getSelectedProject();
    if (targetId === null && view !== ALL_PROJECTS) {
      const target = placed ? projectChoice : NO_PROJECT_VIEW;
      if (view !== target) setSelectedProject(target);
    }
    onStarted?.(result.data);
    if (diarizeMic && captureSetting) {
      void commands.meetingsSetDiarizeMic(result.data.id, true);
    }
    setDiarizeMic(false);
    setAutoNotes(null);
    setHealth(NO_HEALTH);
    notesMeetingRef.current = result.data.id;
    setStoreLoss((loss) => (loss?.meetingId === result.data.id ? loss : null));
    setPhase("recording");
    // Gewaehlte Vorlage der Besprechung zuordnen; ohne Wahl gilt die
    // Standardvorlage (der Motor faellt bei `None` selbst darauf zurueck).
    // Bei einem Termin gilt sonst die Vorlage der Serie (Backend); die
    // Standardvorlage darf sie nicht ueberschreiben, nur eine Wahl des Nutzers.
    const effectiveTemplate = eventChoice ? templateChoice : templateId;
    if (effectiveTemplate) {
      void commands.meetingsSetTemplate(result.data.id, effectiveTemplate);
    }
    if (eventChoice) usedEventKeys.current.add(eventChoice.event.key);
    setEventChoice(null);
    setSuggestionCleared(false);
    if (targetId !== null) {
      setTitle("");
      targetTitleSeen.current = null;
    }
  };

  const startFromCard = (event: CalEvent) => {
    setEventChoice({ event, mode: "prompt" });
    setTitle(event.title);
    openConsent();
  };

  // "Als Naechstes" (Projekte-Spalte) bittet um den Startdialog zu einem Termin.
  const startFromCardRef = useRef(startFromCard);
  startFromCardRef.current = startFromCard;
  const phaseRef = useRef(phase);
  phaseRef.current = phase;
  useEffect(() => {
    const consume = () => {
      const request = takeStartRequest();
      // Laeuft schon eine Aufnahme, gilt der Wunsch nicht mehr.
      if (request && phaseRef.current === "idle") {
        startFromCardRef.current(request.event);
      }
    };
    consume();
    return subscribeStartRequest(consume);
  }, []);

  // G1: die Startflaeche des leeren Eintrags (Mitte) bittet um den Startdialog.
  useStartDialogRequest(() => {
    if (phaseRef.current === "idle") openConsent();
  });

  const clearEventChoice = () => {
    setEventChoice(null);
    setSuggestionCleared(true);
  };

  const pause = () => {
    void commands.meetingsPause();
  };

  const resume = () => {
    void commands.meetingsResume();
  };

  const stop = async () => {
    setBusy(true);
    // Ungespeicherte Notizen sichern, bevor die Aufnahme endet: danach laeuft
    // der Auto-Lauf und liest den Notizblock.
    const notesSaved = await flushAllNotes();
    setNotesWarning(!notesSaved);
    const result = await commands.meetingsStop();
    setBusy(false);
    if (result.status === "error") {
      setError(translateMeetingError(result.error, t));
      return;
    }
    setPhase("idle");
    setStoreNotice(null);
    setElapsedMs(0);
    setTitle("");
    setEventChoice(null);
    setSuggestionCleared(false);
    setMicLevel(0);
    setSystemLevel(0);
    setStartedWithSystem(null);
    setHealth(NO_HEALTH);
  };

  const recording = phase === "recording";
  const paused = phase === "paused";
  const active = recording || paused;
  const showSystem = startedWithSystem ?? captureSetting;
  // G4 (#499): die Vorbereitung gehoert zum Termin der naechsten bzw. laufenden Aufnahme.
  const prepEvent =
    eventChoice?.event ?? (!active && !suggestionCleared ? suggestion : null);

  // Ein Text je Ursache: Ueberlauf und fehlende Spracherkennung betreffen
  // beide Kanaele, sollen aber nur einmal erscheinen.
  const healthTexts = (): string[] => {
    const out: string[] = [];
    for (const channel of [0, 1]) {
      if (channel === 1 && !showSystem) continue;
      const c = health.conditions[channel];
      if (c === "queue_overflow") {
        out.push(t("meetings.record.health.queue_overflow"));
      } else if (c) {
        out.push(
          t(`meetings.record.health.${channel === 0 ? "mic" : "system"}.${c}`),
        );
      }
      const sticky = health.sticky[channel];
      if (sticky) out.push(t(`meetings.record.health.${sticky}`));
    }
    return [...new Set(out)];
  };

  // Mikrofon ohne Signal: Direktlink zur Geraetewahl (lva#665 D).
  const micTrouble =
    health.conditions[0] === "no_data" ||
    health.conditions[0] === "digital_zero" ||
    health.conditions[0] === "silent";

  const autoNotesText = (state: AutoNotes): string => {
    if (state.kind === "running") {
      return t("meetings.record.autoNotes.running", {
        step: state.step,
        total: state.total,
      });
    }
    if (state.kind === "done") return t("meetings.record.autoNotes.done");
    return AUTO_NOTES_CODES.has(state.code)
      ? t(`meetings.record.autoNotes.failed.${state.code}`)
      : t("meetings.record.autoNotes.failed.generic");
  };

  const healthWarnings = active ? healthTexts() : [];
  const warningCount = healthWarnings.length +
    [notesWarning, error, storeNotice, storeLoss, active && startNotice].filter(Boolean).length;

  return (
    <div data-testid="rec-recorder">
      <div className="space-y-3">
        <div
          ref={noticesRef}
          tabIndex={-1}
          role="region"
          aria-label={t("meetings.capsule.warnings", { count: warningCount })}
          aria-live="polite"
          data-testid="recording-notices"
          className="space-y-2 empty:hidden"
        >
          {notesWarning && (
            <Alert variant="warning">{t("meetings.notes.notSaved")}</Alert>
          )}
          {error && <Alert variant="error">{error}</Alert>}
          {storeNotice && (
            <Alert variant="error">{t("meetings.errors.deltaStoreFailed")}</Alert>
          )}
          {storeLoss && (
            <Alert variant="error">{translateMeetingError(storeLoss.message, t)}</Alert>
          )}
          {active && startNotice && (
            <div data-testid="start-notice">
              <Alert variant="warning">{startNotice}</Alert>
            </div>
          )}
          {healthWarnings.length > 0 && (
            <div data-testid="health-warnings" className="space-y-2">
              {healthWarnings.map((text) => (
                <div key={text} data-testid="health-warning">
                  <Alert variant="warning">{text}</Alert>
                </div>
              ))}
              {micTrouble && (
                <Button
                  variant="secondary"
                  size="sm"
                  data-testid="health-choose-mic"
                  onClick={() => openSettingsTab("input", "microphone")}
                >
                  {t("meetings.record.health.chooseMic")}
                </Button>
              )}
            </div>
          )}
        </div>
        {!active && autoNotes && (
          <div data-testid="auto-notes-status" data-state={autoNotes.kind}>
            <Alert
              variant={
                autoNotes.kind === "failed"
                  ? "warning"
                  : autoNotes.kind === "done"
                    ? "success"
                    : "info"
              }
            >
              {autoNotesText(autoNotes)}
            </Alert>
          </div>
        )}

        {!active ? (
          <div
            className="flex items-center gap-2"
            role="group"
            aria-label={t("meetings.title")}
            data-testid="rec-start"
          >
            <Button
              onClick={openConsent}
              disabled={busy}
              className="h-[36px] min-w-0 flex-1"
              title={t("meetings.recorder.startHint")}
            >
              <Mic width={16} height={16} aria-hidden="true" />
              {t("meetings.record.start")}
            </Button>
            <MeetingImportAction
              busy={importApi.busy}
              onPick={importApi.pick}
            />
            <YoutubeLinkAction />
            <RecordingOptions active={false} />
          </div>
        ) : (
          <RecordingCapsule>
            <div
              role="region"
              aria-label={t("meetings.capsule.title")}
              className="pointer-events-auto flex max-w-full flex-wrap items-center justify-center gap-x-2 gap-y-2 rounded-3xl border border-mid-gray/30 bg-background px-3 py-2 shadow-lg"
              data-testid="rec-live"
              data-state={paused ? "paused" : "recording"}
            >
              <span
                className="inline-flex items-center gap-1.5 text-sm font-medium"
                data-testid="rec-state-chip"
              >
                <span
                  aria-hidden="true"
                  className={`h-2.5 w-2.5 rounded-full bg-red-500 ${
                    paused ? "opacity-50" : "motion-safe:animate-pulse"
                  }`}
                />
                {paused
                  ? t("meetings.recorder.paused")
                  : t("meetings.recorder.running")}
              </span>
              <span
                className="text-sm tabular-nums text-text/80"
                data-testid="rec-clock"
                title={t("meetings.recorder.clock")}
              >
                {formatClock(elapsedMs)}
              </span>
              <MiniLevels
                mic={micLevel}
                system={systemLevel}
                showSystem={showSystem}
                title={`${t("meetings.recorder.levelsName")}: ${t(
                  "meetings.recorder.levelsHint",
                )}`}
              />
              <div
                className="flex items-center gap-2"
                role="group"
                aria-label={t("meetings.title")}
              >
                <IconAction
                  icon={paused ? Play : Pause}
                  label={
                    paused
                      ? t("meetings.record.resume")
                      : t("meetings.record.pause")
                  }
                  description={
                    paused
                      ? t("meetings.recorder.resumeHint")
                      : t("meetings.recorder.pauseHint")
                  }
                  testId={paused ? "rec-resume" : "rec-pause"}
                  onClick={paused ? resume : pause}
                  disabled={busy}
                />
                <IconAction
                  icon={Square}
                  iconClassName="text-red-500"
                  label={t("meetings.record.stop")}
                  description={t("meetings.recorder.stopHint")}
                  testId="rec-stop"
                  onClick={() => void stop()}
                  disabled={busy}
                />
                <RecordingOptions active />
                {recordingIdRef.current && (
                  <ParticipantNoticeButton meetingId={recordingIdRef.current} />
                )}
              </div>
              {warningCount > 0 && (
                <button
                  type="button"
                  data-testid="rec-warning-link"
                  className="flex max-w-full items-center gap-1 rounded-md bg-yellow-500/10 px-2 py-1 text-xs text-text hover:bg-yellow-500/20 focus-visible:outline focus-visible:outline-logo-primary"
                  onClick={() => {
                    noticesRef.current?.focus({ preventScroll: true });
                    noticesRef.current?.scrollIntoView({ block: "nearest" });
                  }}
                >
                  <AlertTriangle width={14} height={14} aria-hidden="true" />
                  {t("meetings.capsule.warnings", { count: warningCount })}
                </button>
              )}
            </div>
          </RecordingCapsule>
        )}

        {prepEvent && <PrepCard eventKey={prepEvent.key} />}

      </div>

      <StartRecordingDialog
        open={consentOpen}
        onOpenChange={setConsentOpen}
        busy={busy}
        onConfirm={(token) => void confirmStart(token)}
        title={title}
        onTitleChange={setTitle}
        eventChoice={eventChoice?.event ?? null}
        onClearEvent={clearEventChoice}
        targetTitle={target?.title ?? null}
        folders={projects}
        projectId={projectChoice}
        onProjectChange={setProjectChoice}
        templateId={templateId}
        onTemplateChange={(id) => setTemplateChoice(id)}
        captureSystem={captureSetting}
        onCaptureSystemChange={(value) =>
          void updateSetting("meeting_capture_system", value)
        }
        diarizeMic={diarizeMic}
        onDiarizeMicChange={setDiarizeMic}
      />
    </div>
  );
};
