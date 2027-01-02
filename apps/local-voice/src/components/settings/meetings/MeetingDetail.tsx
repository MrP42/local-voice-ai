import { discardNotesDraft } from "./notes/useNotesAutosave";
import React, {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { useTranslation } from "react-i18next";
import { createPortal } from "react-dom";
import {
  ArrowDown,
  LayoutTemplate,
  Library,
  Pencil,
  Sparkles,
} from "lucide-react";
import { toast } from "sonner";
import { listen } from "@tauri-apps/api/event";
import { convertFileSrc } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import {
  commands,
  events,
  type Citation,
  type Folder,
  type Meeting,
  type MeetingSpeaker,
  type Participant,
  type StoredSegment,
} from "@/bindings";
import { ActionMenu } from "../../ui/ActionMenu";
import { Alert } from "../../ui/Alert";
import { Button } from "../../ui/Button";
import { openSettingsTab } from "@/lib/openSettingsTab";
import { Dialog } from "../../ui/Dialog";
import { Textarea } from "../../ui/Textarea";
import {
  AudioPlayer,
  AudioPlayerGroup,
  type AudioPlayerHandle,
} from "../../ui/AudioPlayer";
import type { SlideRefs } from "../../whats-new/MarkdownContent";
import { MyNotesView } from "./notes/MyNotesView";
import { EnhancedNotesView } from "./notes/EnhancedNotesView";
import { MeetingTemplatePicker } from "./notes/TemplatePicker";
import { TemplateManagerDialog } from "./notes/TemplateManagerDialog";
import { ParticipantsPopover } from "./ParticipantsPopover";
import { useTemplateInfo } from "./useTemplateInfo";
import { FolderPickerDialog } from "./search/FolderPickerDialog";
import { MeetingActions } from "./MeetingActions";
import { MeetingDetailsDialog } from "./MeetingDetailsDialog";
import { MeetingHeader } from "./MeetingHeader";
import { EmptyStartCard } from "./EmptyStartCard";
import { isEmptyEntry } from "./emptyEntry";
import { RetranscribeDialog } from "./RetranscribeDialog";
import { TrimAudioDialog } from "./TrimAudioDialog";
import { SpeakerPopover } from "./SpeakerPopover";
import { SpeakerNamesDialog } from "./SpeakerNamesDialog";
import { SpeakerSharesTable } from "./SpeakerSharesTable";
import { SpeakerSuggestionHints } from "./SpeakerSuggestionHints";
import { useNameSuggestions } from "./useNameSuggestions";
import { useSettings } from "@/hooks/useSettings";
import { deleteErrorText, translateMeetingError } from "./meetingErrors";
import { enhanceErrorText, SOURCE_HIGHLIGHT_MS } from "@/lib/meetingNotes";
import { minutesErrorCode, minutesErrorDetail } from "@/lib/meetingMinutes";
import { onOpenMeetingAiRelease } from "@/lib/meetingAiRelease";
import { notifyMeetingsChanged } from "@/lib/meetingsBus";
import {
  isCenterTab,
  type CenterTab,
  type LowerTab,
  type NotesTab,
} from "@/lib/meetingTabs";
import { mergeSegments } from "@/lib/meetingSegments";
import {
  canDetectSlides,
  marksBySegment,
  slideAt,
  slideById,
  slideByNumber,
  slideMarks,
  slideStartMs,
  slidesErrorKey,
  visibleSlides,
} from "@/lib/meetingSlides";
import { FollowupDialog } from "./FollowupDialog";
import { DocumentsPanel } from "./documents/DocumentsPanel";
import { PROTOCOL_KEY, readDocType } from "./documents/docTypes";
import type { DocActions, PendingDocAction } from "./docActions";
import { MeetingExportDialog } from "./MeetingExportDialog";
import { PeopleDialog } from "./people/PeopleDialog";
import type { PersonRef } from "./people/PersonPopover";
import { useMeetingProgress } from "@/hooks/useMeetingJobs";
import { useImportQueue } from "@/hooks/useImportQueue";
import { heldForRecording, queuePlace } from "@/lib/meetingQueue";
import { usePersistentState } from "@/hooks/usePersistentState";
import { ProgressLine } from "./ProgressLine";
import { isAskKey } from "./ask/useAskFloat";
import { useSectionActive } from "../../shell/KeepAlive";
import { audioTranscriptPlayer } from "./transcriptPlayer";
import { createPlayback, segmentAt } from "./playback";
import { PlayDock } from "./PlayDock";
import { FindBar, FindToggle } from "./find/FindBar";
import { FindMarks } from "./find/FindMarks";
import { FIND_KEY_ARIA } from "./find/transcriptFind";
import {
  FIND_TRIGGER_TESTID,
  useFindKeyLabel,
  useTranscriptFind,
} from "./find/useTranscriptFind";
import { useMeetingParts } from "./parts/useMeetingParts";
import { AppendNotice, PartsDialog, PartsTrigger } from "./parts/PartsChip";
import { PartDivider, partStartsBySegment } from "./parts/PartDivider";
import { canAppendAudio, useAppendAudio } from "./parts/useAppendAudio";
import { SlideMarkRow } from "./slides/SlideMark";
import { SlideViewer } from "./slides/SlideViewer";
import { SlidesPanel } from "./slides/SlidesPanel";
import { startSlideDetection } from "./slides/useSlidesBackground";
import { useMeetingSlides } from "./slides/useMeetingSlides";
import { useYoutubeSource, YOUTUBE_SOURCE } from "./youtube/useYoutubeSource";
import { CompareView } from "./variants/CompareView";
import { ProvenanceArea } from "./variants/ProvenanceArea";
import { VariantChip } from "./variants/VariantChip";
import { YoutubeTranscriptTools } from "./variants/YoutubeTranscriptTools";
import { translateVariantError, useVariants } from "./variants/useVariants";
import { LanguageChip } from "./language/LanguageChip";
import { TranslateDialog } from "./language/TranslateDialog";
import {
  DocBasisFields,
  initialDocBasisChoice,
  toDocBasis,
  type DocBasisChoice,
} from "./language/DocBasisFields";
import { storeOutputLanguage, useLanguageInfo } from "./language/languages";
import { documentBasisText, useDocumentBasis } from "./language/documentBasis";
import { useRegenerateGuard } from "./useRegenerateGuard";
import { DiarizationModelButton } from "./DiarizationModelButton";
import { TabList } from "../../ui/TabList";
import {
  DEFAULT_DOUBLE_CLICK_INTERVAL_MS,
  loadDoubleClickInterval,
} from "@/lib/doubleClickInterval";

const formatMmSs = (ms: number) => {
  const totalSeconds = Math.max(0, Math.floor(ms / 1000));
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return `${minutes}:${seconds.toString().padStart(2, "0")}`;
};

const channelLabelKey = (channel: number, source: string) => {
  switch (channel) {
    case 0:
      return "meetings.live.me";
    // #537: bei einer YouTube-Besprechung ist der Systemton die ganze Aufnahme,
    // keine "Gegenseite".
    case 1:
      return source === "youtube"
        ? "meetings.live.mixed"
        : "meetings.live.remote";
    default:
      return "meetings.live.mixed";
  }
};

/** Die Stellen der Aufnahmen-Seite, in die die Detailansicht ihre Teile legt. */
export interface MeetingDetailSlots {
  content: HTMLElement | null;
  controls: HTMLElement | null;
  /** Notizen und KI-Notizen (Reiter rechts unten). */
  notes: HTMLElement | null;
  /** lva#1026: Platz der schwebenden Wiedergabe-Leiste. */
  dock?: HTMLElement | null;
}

/** Steht eine Textauswahl (nicht nur ein Cursor) in `el`? */
const selectsIn = (el: Element): boolean => {
  const selection = window.getSelection();
  return (
    !!selection && !selection.isCollapsed && selection.containsNode(el, true)
  );
};

interface MeetingDetailProps {
  meeting: Meeting;
  /** Bereiche der Aufnahmen-Seite, in die gerendert wird (Portale). Fehlt ein
      Bereich (eingeklappt, anderer Reiter), bleibt der Zustand trotzdem hier. */
  slots: MeetingDetailSlots;
  /** Der Reiter der Mitte (Transkript, Protokoll, Vergleich). */
  centerTab: CenterTab;
  onCenterTab: (tab: CenterTab) => void;
  /** Der Notizen-Reiter, der eingehaengt bleibt, solange die Fragen offen sind. */
  notesTab: NotesTab;
  onLowerTab: (tab: LowerTab) => void;
  /** Der Fragen-Reiter zeigt den Chat dieser Besprechung. */
  chatOpen: boolean;
  onChatToggle: () => void;
  /** Propagates a title change back to the list, which owns the record. */
  onMeetingChange: (meeting: Meeting) => void;
  /** Die Besprechung wurde ueber das Menue geloescht (die Seite waehlt ab). */
  onDeleted?: (id: string) => void;
  /** M4-P4e: Sprung aus einem Chat ausserhalb (global); `nonce` je Klick neu. */
  jumpRequest?: { citation: Citation; nonce: number } | null;
  /**
   * lva#1029: aus „Suche und Befehle“ die Suche im Transkript mit diesem Text
   * öffnen (Reiter Transkript, erster Treffer im Blick, keine Wiedergabe); `nonce` je
   * Auswahl neu.
   */
  findRequest?: { meetingId: string; query: string; nonce: number } | null;
  /** M5-P5d: Popover einer Person -> Liste auf ihre Besprechungen eingrenzen. */
  onPersonFilter?: (person: PersonRef) => void;
  /** M5-P5d: Popover einer Person -> Chat ueber alle Besprechungen mit ihr. */
  onPersonAsk?: (person: PersonRef) => void;
  /** Diese Besprechung wird gerade aufgenommen (Notizblock mit Zeitstempel,
      Transkript waechst mit, keine Bearbeitung und kein Loeschen). */
  live?: boolean;
  /** Schmales Fenster: die Aktionen wandern ins Menue des Kopfes. */
  compact?: boolean;
  /**
   * G1 (#70): die Wege, einen LEEREN Eintrag zu fuellen (Startflaeche in der
   * Mitte). Ohne Angabe gibt es keine Startflaeche.
   */
  fill?: {
    record: () => void;
    importFile: () => void;
    link: () => void;
    recordDisabled: boolean;
    importDisabled: boolean;
  };
  /** G1: der Titel ist gleich nach dem Anzeigen umbenennbar (eben angelegt). */
  autoRename?: boolean;
  onAutoRenameStarted?: () => void;
  /** lva#505: Portalziel fuer PrepCard im Reiter Meine Notizen (PrepSlotContext). */
  onPrepSlot?: (element: HTMLDivElement | null) => void;
}

export const MeetingDetail: React.FC<MeetingDetailProps> = ({
  meeting,
  slots,
  centerTab,
  onCenterTab: setCenterTab,
  notesTab,
  onLowerTab,
  chatOpen,
  onChatToggle,
  onMeetingChange,
  onDeleted,
  jumpRequest,
  findRequest,
  onPersonFilter,
  onPersonAsk,
  live = false,
  compact = false,
  fill,
  autoRename = false,
  onAutoRenameStarted,
  onPrepSlot,
}) => {
  const { t, i18n } = useTranslation();
  const meetingId = meeting.id;
  // Mehrere Audiodateien (Teile): Teilliste, wartende Teile, Anhaengen.
  const { info: partsInfo, reload: reloadParts } = useMeetingParts(meetingId);
  const [partsOpen, setPartsOpen] = useState(false);
  const appendAudio = useAppendAudio(meeting);
  const emptyEntry = isEmptyEntry(meeting);
  const meetingTitle = meeting.title;
  // Dialoge und Anfragen aus Menue und Kopf.
  const [detailsOpen, setDetailsOpen] = useState(false);
  useEffect(
    () => onOpenMeetingAiRelease(meetingId, () => setDetailsOpen(true)),
    [meetingId],
  );
  const [retranscribeOpen, setRetranscribeOpen] = useState(false);
  // lva#522: Aufnahme zuschneiden.
  const [trimOpen, setTrimOpen] = useState(false);
  // G5: Vorbelegung des Neu-Transkribierens (aus dem Sprach-Chip) und die Uebersetzung.
  const [retranscribeInitial, setRetranscribeInitial] = useState<{
    language: string;
    modelId: string | null;
  } | null>(null);
  const [translateOpen, setTranslateOpen] = useState(false);
  const [speakersOpen, setSpeakersOpen] = useState(false);
  const [templateOpen, setTemplateOpen] = useState(false);
  const [moveOpen, setMoveOpen] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [renameNonce, setRenameNonce] = useState(0);
  // Projekte (= Ordner der obersten Ebene): alle, und die dieser Besprechung.
  const [allFolders, setAllFolders] = useState<Folder[]>([]);
  const [meetingFolderIds, setMeetingFolderIds] = useState<string[]>([]);
  // Die Reiter (Mitte, rechts unten) gehoeren der Seite und bleiben ueber
  // Neuladen, Seitenwechsel und Neustart.
  // Eine laufende Aufnahme zeigt das Live-Transkript in der Mitte und den
  // Notizblock rechts; danach darf jeder Reiter wechseln.
  const onCenterTabRef = useRef(setCenterTab);
  onCenterTabRef.current = setCenterTab;
  const onLowerTabRef = useRef(onLowerTab);
  onLowerTabRef.current = onLowerTab;
  useEffect(() => {
    if (!live) return;
    setCenterTab("transcript");
    onLowerTabRef.current("notes");
  }, [live, setCenterTab]);
  // A3: Fassungen des Transkripts; der Reiter Vergleich erscheint ab zwei.
  const { variants, reload: reloadVariants } = useVariants(meetingId);
  const reloadVariantsRef = useRef(reloadVariants);
  reloadVariantsRef.current = reloadVariants;
  // G5: Sprache des Transkripts (Chip im Kopf); neu lesen, wenn sich Status, Sprache oder
  // die Fassungen aendern (Neu-Transkription, Uebersetzung, Wechsel).
  const { info: languageInfo, setInfo: setLanguageInfo } = useLanguageInfo(
    meetingId,
    `${meeting.status}|${meeting.language ?? ""}|${variants
      .map((v) => `${v.id}:${v.active ? 1 : 0}:${v.language ?? ""}`)
      .join(",")}`,
  );
  // D4: Folien aus dem Video; der Reiter erscheint, sobald es welche gibt. Ein
  // Lauf, den der Nutzer hier gestartet hat, holt den Reiter nach vorn.
  const slidesStartedHere = useRef(false);
  const slidesState = useMeetingSlides(meetingId, (event, list) => {
    if (
      slidesStartedHere.current &&
      event.kind === "done" &&
      visibleSlides(list).length > 0
    ) {
      setCenterTab("slides");
    }
    slidesStartedHere.current = false;
  });
  const { slides } = slidesState;
  const [slideViewerId, setSlideViewerId] = useState<string | null>(null);
  const [activeSlideId, setActiveSlideId] = useState<string | null>(null);
  const [slideJump, setSlideJump] = useState<{ id: string } | null>(null);
  const slidesRef = useRef(slides);
  slidesRef.current = slides;
  const centerTabs = [
    { id: "transcript" as const, label: t("meetings.detail.transcriptTab") },
    { id: "notes" as const, label: t("meetings.sheet.myNotes") },
    // Owner-Annahme 1 (Entwurf 2026-10-13, offen): der Reiter soll "Dokumente" heissen.
    // Bis Patrick entscheidet, bleibt "Protokoll" (rund 30 Test-Locators haengen am
    // Namen); die Dokumenttypen stehen als Leiste im Reiter (`DocumentsPanel`).
    { id: "minutes" as const, label: t("meetings.detail.minutesTab") },
    ...(slides.length > 0
      ? [{ id: "slides" as const, label: t("meetings.slides.tab") }]
      : []),
    ...(variants.length >= 2
      ? [{ id: "compare" as const, label: t("meetings.variants.compareTab") }]
      : []),
  ];
  // Ohne zwei Fassungen gibt es nichts zu vergleichen.
  useEffect(() => {
    if (centerTab === "compare" && variants.length < 2)
      setCenterTab("transcript");
  }, [centerTab, variants.length, setCenterTab]);
  // Ohne Folien (nach dem Laden) gibt es den Reiter nicht.
  useEffect(() => {
    if (centerTab === "slides" && slidesState.loaded && slides.length === 0)
      setCenterTab("transcript");
  }, [centerTab, slidesState.loaded, slides.length, setCenterTab]);
  useEffect(() => {
    setSlideViewerId(null);
    setActiveSlideId(null);
  }, [meetingId]);
  const [segments, setSegments] = useState<StoredSegment[]>([]);
  // M3-P3c: Sprecher (Namen, Anteile), Epoche der Segmentnummern und Hinweise
  // zur Sprechertrennung (`metadata_json.diarize`).
  const [speakers, setSpeakers] = useState<MeetingSpeaker[]>([]);
  const [segmentEpoch, setSegmentEpoch] = useState<number | null>(null);
  const [speakerNotices, setSpeakerNotices] = useState<string[]>([]);
  // Quellsprung aus den KI-Notizen: das Segment bleibt kurz markiert.
  const [highlightIndex, setHighlightIndex] = useState<number | null>(null);
  const highlightTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const transcriptRef = useRef<HTMLDivElement>(null);
  // P8a: laufende Verarbeitung dieser Besprechung (Fortschritt, Pause, Stopp).
  const progressMap = useMeetingProgress();
  const jobProgress = progressMap[meetingId];
  // G5: Grundlage und Ausgabesprache von Protokoll und KI-Notizen (Info-Dialog); neu
  // lesen, sobald eine Verarbeitung endet, der Reiter wechselt oder der Dialog sich
  // oeffnet (ein Lauf ohne Fortschrittsmeldung bliebe sonst veraltet).
  const basisKey = `${jobProgress ? "run" : "idle"}|${centerTab}|${notesTab}|${detailsOpen ? "open" : "closed"}`;
  const minutesBasis = useDocumentBasis(meetingId, "minutes", null, basisKey);
  const notesBasis = useDocumentBasis(
    meetingId,
    "enhanced_notes",
    null,
    basisKey,
  );
  // U7: Import-Warteschlange: Platz solange die Besprechung wartet, und ob ihr
  // laufender Import wegen einer Aufnahme angehalten ist.
  const importQueue = useImportQueue();
  const queuePosition =
    meeting.status === "queued" ? queuePlace(importQueue, meetingId) : null;
  const held = heldForRecording(importQueue, meetingId);
  // Nur das Transkript waechst mit: Notizen und Protokoll aendern es nicht.
  const transcribing =
    meeting.status === "processing" ||
    (jobProgress !== undefined &&
      jobProgress.phase !== "notes" &&
      jobProgress.phase !== "minutes" &&
      jobProgress.phase !== "translation" &&
      jobProgress.phase !== "slides");
  // Das Transkript waechst gerade: Aufnahme oder Verarbeitung.
  const growing = live || transcribing;
  // lva#688: Ende ohne einen einzigen Abschnitt (Ereignis `no_speech`).
  const [noSpeech, setNoSpeech] = useState(false);
  // Automatisch mitscrollen: Schalter (gemerkt) und "folgt gerade". Blaettert
  // der Nutzer hoch, pausiert das Mitscrollen, bis er wieder ans Ende scrollt
  // oder den Schalter benutzt.
  const [autoScrollPref, setAutoScrollPref] = usePersistentState<"on" | "off">(
    "meetings.autoscroll",
    "on",
    (v) => v === "on" || v === "off",
  );
  const autoScroll = autoScrollPref === "on";
  const [following, setFollowing] = useState(true);
  const [continuing, setContinuing] = useState(false);
  const [continueError, setContinueError] = useState<string | null>(null);
  // Erhoeht sich, wenn sich die Segmente ersetzt haben koennten (Laden,
  // Neu-Transkription): die KI-Notizen lesen dann die Epoche neu.
  const [epochKey, setEpochKey] = useState(0);
  // Sprungmarken: Kanal 1 (Gegenseite) liegt in der Systemaufnahme, alles
  // andere (Mikrofon, Import als Mischkanal) im Mikrofon-/Import-Player.
  const micPlayerRef = useRef<AudioPlayerHandle | null>(null);
  const systemPlayerRef = useRef<AudioPlayerHandle | null>(null);
  // lva#1026: ein Wiedergabezustand für Spur-Player, Wiedergabe-Leiste und die
  // laufende Transkriptzeile (dieselben <audio>, keine zweite Quelle).
  const playback = useMemo(() => createPlayback(), []);
  const micControl = useCallback(
    (handle: AudioPlayerHandle | null) => {
      micPlayerRef.current = handle;
      playback.attach("mic", handle);
    },
    [playback],
  );
  const systemControl = useCallback(
    (handle: AudioPlayerHandle | null) => {
      systemPlayerRef.current = handle;
      playback.attach("system", handle);
    },
    [playback],
  );
  const hasAudio = Boolean(
    meeting?.mic_audio_path || meeting?.system_audio_path,
  );
  // Ein Klick auf eine Zeitmarke spricht diesen Player an. Heute ist das das
  // Audio der Besprechung; ein YouTube-Player (#66) setzt hier seine eigene
  // Umsetzung ein, das Transkript bleibt unveraendert.
  // Eine YouTube-Besprechung hat statt des Audios den YouTube-Player (#66).
  const youtube = useYoutubeSource(meeting);
  // #537/lva#538: hat die YouTube-Besprechung eine eigene Aufnahme (Mitschnitt beim
  // Abspielen), liegen die Zeitmarken auf der Zeitachse DER AUFNAHME, nicht der
  // Videozeit: Pausen, Werbung und Suchsprünge verschieben beide gegeneinander. Ein
  // Sprung in den YouTube-Player träfe dann die falsche Stelle; die Zeitmarken spielen
  // deshalb die Aufnahme ab (solange sie läuft, gibt es noch nichts zu spielen).
  const recordedFromPlayback = youtube.source !== null && hasAudio;
  const player =
    (!recordedFromPlayback && youtube.player) ||
    audioTranscriptPlayer(
      micPlayerRef,
      systemPlayerRef,
      hasAudio && !(recordedFromPlayback && live),
    );
  // D4: die aktuelle Folie folgt der Abspielzeit des Audios; der Zustand springt
  // nur bei einem Folienwechsel um, nicht bei jedem Zeitschritt.
  const onPlayTime = useCallback((seconds: number) => {
    const id = slideAt(slidesRef.current, seconds * 1000);
    setActiveSlideId((prev) => (prev === id ? prev : id));
  }, []);
  // Die Zeitmarken im Protokoll lesen den Player beim Klick, nicht beim Zeichnen.
  const playerRef = useRef(player);
  playerRef.current = player;
  // lva#1026: die Zeile, die gerade klingt (nur solange die Leiste offen ist). Die Seite
  // zeichnet nur neu, wenn die Zeile wechselt, nicht bei jedem Zeitschritt.
  const playingIndex = useSyncExternalStore(playback.subscribe, () => {
    const state = playback.get();
    return state.open
      ? segmentAt(segments, state.time * 1000, state.track)
      : null;
  });
  const rowClickTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const [rowClickDelayMs, setRowClickDelayMs] = useState(
    DEFAULT_DOUBLE_CLICK_INTERVAL_MS,
  );
  useEffect(() => {
    let active = true;
    void loadDoubleClickInterval(commands.systemDoppelklickzeit).then((ms) => {
      if (active) setRowClickDelayMs(ms);
    });
    return () => {
      active = false;
    };
  }, []);
  useEffect(
    () => () => {
      if (rowClickTimer.current) clearTimeout(rowClickTimer.current);
    },
    [],
  );
  /**
   * lva#1026: Klick in eine Transkriptzeile spielt ab ihrem Anfang. Bedienelemente in der
   * Zeile (Zeitmarke, Sprecher, Bearbeiten) behalten ihren Klick; eine Textauswahl
   * (Ziehen, Doppel- und Dreifachklick) springt nicht.
   */
  const onRowClick = (
    event: React.MouseEvent<HTMLDivElement>,
    segment: StoredSegment,
  ) => {
    if (rowClickTimer.current) clearTimeout(rowClickTimer.current);
    rowClickTimer.current = null;
    if (!player.canSeek || editingIndex === segment.segment_index) return;
    if (event.detail > 1) return;
    const target = event.target;
    if (
      target instanceof Element &&
      target.closest(
        "button, a, input, textarea, select, [role='button'], [contenteditable='true']",
      )
    ) {
      return;
    }
    const row = event.currentTarget;
    if (selectsIn(row)) return;
    rowClickTimer.current = setTimeout(() => {
      rowClickTimer.current = null;
      if (selectsIn(row)) return;
      playerRef.current.seek(segment.start_ms, segment.channel);
    }, rowClickDelayMs);
  };
  const slideMarksBySegment = useMemo(
    () => marksBySegment(segments, slideMarks(slides)),
    [segments, slides],
  );

  /**
   * Quelle einer KI-Notiz: das Segment im Transkript (Mitte) markieren und
   * (solange es einen Player gibt) ab der Stelle abspielen. Die KI-Notizen rechts
   * bleiben dabei stehen; nur wenn die Mitte gerade das Protokoll zeigt, wechselt
   * sie zum Transkript, damit die Stelle zu sehen ist.
   */
  const jumpToSource = (segmentIndex: number) => {
    const segment = segments.find((s) => s.segment_index === segmentIndex);
    if (!segment) return;
    setCenterTab("transcript");
    setHighlightIndex(segmentIndex);
    if (highlightTimer.current) clearTimeout(highlightTimer.current);
    highlightTimer.current = setTimeout(
      () => setHighlightIndex(null),
      SOURCE_HIGHLIGHT_MS,
    );
    if (player.canSeek) player.seek(segment.start_ms, segment.channel);
  };

  useEffect(
    () => () => {
      if (highlightTimer.current) clearTimeout(highlightTimer.current);
    },
    [],
  );

  // P8a: neue Segmente waehrend der Verarbeitung -> ans Ende scrollen, solange
  // der Schalter an ist und der Nutzer nicht weggescrollt hat.
  useLayoutEffect(() => {
    if (!growing || !autoScroll || !following || !slots.content) {
      return;
    }
    const el = transcriptRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [segments, growing, autoScroll, following, slots.content, centerTab]);

  useEffect(() => {
    setFollowing(true);
  }, [meetingId]);

  const onTranscriptScroll = () => {
    const el = transcriptRef.current;
    if (!el) return;
    // Am Ende (mit etwas Spiel) folgt das Mitscrollen wieder, sonst pausiert es.
    setFollowing(el.scrollHeight - el.scrollTop - el.clientHeight < 24);
  };

  /** "Zum Neuesten": wieder mitlaufen und ans Ende springen. */
  const toLiveEnd = () => {
    setAutoScrollPref("on");
    setFollowing(true);
    const el = transcriptRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  };

  const continueProcessing = async () => {
    setContinuing(true);
    setContinueError(null);
    const result = await commands.meetingsContinue(meetingId);
    setContinuing(false);
    if (result.status === "error") {
      setContinueError(translateMeetingError(result.error, t));
    }
  };

  // Nach dem Wechsel in den Transkript-Reiter steht die Zeile erst im DOM.
  useEffect(() => {
    if (highlightIndex === null || !slots.content) return;
    transcriptRef.current
      ?.querySelector<HTMLElement>(`[data-segment-index="${highlightIndex}"]`)
      ?.scrollIntoView({ block: "center", behavior: "smooth" });
  }, [highlightIndex, slots.content, centerTab]);

  // M4-P4e: Chat (Strg+J) und Belegsprung.
  // M6-P6c: Follow-up-Mail
  const [followupOpen, setFollowupOpen] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const notesRef = useRef<HTMLDivElement>(null);
  const aiNotesRef = useRef<HTMLDivElement>(null);
  // Nach dem ersten Oeffnen bleiben auch bearbeitete KI-Notizen eingehaengt.
  const [aiSeen, setAiSeen] = useState(notesTab === "ai");
  useEffect(() => {
    if (notesTab === "ai") setAiSeen(true);
  }, [notesTab]);
  const [noteTarget, setNoteTarget] = useState<{
    selector: string;
    nonce: number;
  } | null>(null);

  // lva#1025: Strg+J (macOS ⌘J) schaltet das schwebende Fragen-Feld; nur solange
  // diese Seite sichtbar ist (KeepAlive) und kein modaler Dialog offen ist. Die
  // Taste fuegt nichts ein, ein Textfeld behaelt seinen Inhalt.
  const sectionActive = useSectionActive();
  useEffect(() => {
    if (!sectionActive) return;
    const onKey = (e: KeyboardEvent) => {
      if (!isAskKey(e)) return;
      e.preventDefault();
      onChatToggle();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [onChatToggle, sectionActive]);

  // lva#1030: Suche im Transkript (Strg+F, macOS ⌘F; Symbol rechts im Reiterband).
  // Treffer kommen aus den Daten der Zeilen; der aktuelle rollt in den Blick.
  const find = useTranscriptFind({
    lines: segments,
    active: sectionActive && Boolean(slots.content) && segments.length > 0,
    showTranscript: () => setCenterTab("transcript"),
  });
  const findKeyLabel = useFindKeyLabel();

  /**
   * Beleg aus dem Chat: Transkript-Stelle wie eine KI-Notizen-Quelle
   * (markieren + abspielen), Notizen-Beleg im Reiter Notizen bzw. KI-Notizen
   * markieren.
   */
  const jumpToCitation = (citation: Citation) => {
    // D5: ein Folien-Beleg fuehrt zur Folie (und im Audio an ihre Zeit).
    if (citation.source === "slide") {
      if (citation.ref_key) setSlideJump({ id: citation.ref_key });
      return;
    }
    if (citation.source === "user_notes" || citation.source === "ai_notes") {
      onLowerTab(citation.source === "user_notes" ? "notes" : "ai");
      setCenterTab(citation.source === "user_notes" ? "notes" : "minutes");
      if (citation.ref_key) {
        const attr =
          citation.source === "user_notes" ? "data-block-id" : "data-entry-id";
        setNoteTarget({
          selector: `[${attr}="${CSS.escape(citation.ref_key)}"]`,
          nonce: Date.now(),
        });
      }
      return;
    }
    if (citation.segment_index !== null) jumpToSource(citation.segment_index);
    else setCenterTab("transcript");
  };

  // Notizen laden nach dem Tabwechsel: kurz auf den Block warten, dann
  // markieren (wie das Segment, SOURCE_HIGHLIGHT_MS lang).
  useEffect(() => {
    if (!noteTarget) return;
    let tries = 0;
    let marked: HTMLElement | null = null;
    let clear: ReturnType<typeof setTimeout> | null = null;
    const unmark = () => {
      if (!marked) return;
      delete marked.dataset.highlighted;
      marked.classList.remove("bg-logo-primary/25", "rounded-md");
      marked = null;
    };
    const poll = setInterval(() => {
      const el = notesRef.current?.querySelector<HTMLElement>(noteTarget.selector)
        ?? aiNotesRef.current?.querySelector<HTMLElement>(noteTarget.selector);
      if (!el && ++tries < 30) return;
      clearInterval(poll);
      if (!el) return;
      marked = el;
      el.dataset.highlighted = "true";
      el.classList.add("bg-logo-primary/25", "rounded-md");
      el.scrollIntoView({ block: "center", behavior: "smooth" });
      clear = setTimeout(unmark, SOURCE_HIGHLIGHT_MS);
    }, 100);
    return () => {
      clearInterval(poll);
      if (clear) clearTimeout(clear);
      unmark();
    };
  }, [noteTarget]);

  const [loading, setLoading] = useState(true);
  const [editingIndex, setEditingIndex] = useState<number | null>(null);
  const [copied, setCopied] = useState<"meta" | "plain" | null>(null);
  // lva#1023: Handlungen des Dokuments im Reiter Protokoll für die Menüs im Kopf; ein
  // Eintrag bei geschlossenem Reiter öffnet ihn und wartet, bis das Dokument gelesen ist.
  const [docActions, setDocActions] = useState<DocActions | null>(null);
  const [pendingDoc, setPendingDoc] = useState<PendingDocAction | null>(null);
  useEffect(() => setPendingDoc(null), [meetingId]);
  useEffect(() => {
    if (!pendingDoc || !docActions) return;
    setPendingDoc(null);
    if (!docActions.hasDoc || docActions.editing) return;
    if (pendingDoc === "copy") docActions.copy();
    else docActions.save();
  }, [pendingDoc, docActions]);
  const [transcriptError, setTranscriptError] = useState<string | null>(null);
  const [editText, setEditText] = useState("");
  const [saving, setSaving] = useState(false);

  /**
   * Sprecher, Epoche und Hinweise; ein Fehler lässt den alten Stand stehen.
   * Jeder Aufruf zählt für sich: scheitert einer (auch mit einer Ausnahme),
   * kommen die anderen trotzdem an, sonst bliebe nach dem Benennen der alte
   * Name im Transkript stehen.
   */
  const loadSpeakers = useCallback(async () => {
    const [list, epoch, notices] = await Promise.allSettled([
      commands.meetingSpeakersList(meetingId),
      commands.meetingsSegmentEpoch(meetingId),
      commands.meetingSpeakerNotices(meetingId),
    ]);
    if (list.status === "fulfilled" && list.value.status === "ok")
      setSpeakers(list.value.data ?? []);
    if (epoch.status === "fulfilled" && epoch.value.status === "ok")
      setSegmentEpoch(epoch.value.data);
    if (notices.status === "fulfilled" && notices.value.status === "ok")
      setSpeakerNotices(notices.value.data ?? []);
  }, [meetingId]);

  // Ladevorgang und Ereignisse laufen nebeneinander (bei einer laufenden
  // Aufnahme wachsen die Segmente waehrend des Ladens weiter). Jeder Ladevorgang
  // bekommt eine Nummer; `liveBuffer` sammelt, was per Ereignis seit seinem
  // Beginn eintraf. Das Ergebnis ist die Vereinigung beider nach
  // `segment_index`: nichts doppelt, nichts verloren. Ein `reset` (Neu-
  // Transkription) macht eine laufende Ladung ungueltig.
  const revokedId = useRef<string | null>(null);
  const loadSeq = useRef(0);
  const liveBuffer = useRef<StoredSegment[] | null>(null);
  const loadSegments = useCallback(async () => {
    const seq = ++loadSeq.current;
    liveBuffer.current = [];
    setLoading(true);
    void reloadVariantsRef.current();
    const [result] = await Promise.all([
      commands.meetingsGetSegments(meetingId),
      loadSpeakers(),
    ]);
    if (seq !== loadSeq.current) return;
    const arrived = liveBuffer.current ?? [];
    liveBuffer.current = null;
    setLoading(false);
    setEpochKey((k) => k + 1);
    if (result.status === "ok") {
      // Segments come back in segment_index order, which interleaves
      // channels for a live-recorded meeting - always sort by start_ms.
      setSegments(mergeSegments(mergeSegments([], result.data), arrived));
    }
  }, [meetingId, loadSpeakers]);
  const loadSegmentsRef = useRef(loadSegments);
  loadSegmentsRef.current = loadSegments;

  // M5-P5d: Teilnehmende (Kalender, benannte Sprecher) als Chips in der Kopfzeile.
  const [participants, setParticipants] = useState<Participant[]>([]);
  const [peopleOpen, setPeopleOpen] = useState(false);
  const loadParticipants = useCallback(async () => {
    const result = await commands.meetingParticipants(meetingId);
    if (result.status === "ok") setParticipants(result.data ?? []);
  }, [meetingId]);
  useEffect(() => {
    void loadParticipants();
  }, [loadParticipants]);

  // G4: Vorlage (Chip im Kopf) und Ablage des Protokolls (Info-Dialog).
  const templateInfo = useTemplateInfo(meetingId);
  const [managerOpen, setManagerOpen] = useState(false);
  const [regenOpen, setRegenOpen] = useState(false);
  // Die Wahl in den Vorlagen-Dialogen steht danach im Chip und im Info-Dialog.
  const reloadTemplate = templateInfo.reload;
  useEffect(() => {
    if (!templateOpen && !regenOpen && !managerOpen) {
      void reloadTemplate().catch(() => {});
    }
  }, [templateOpen, regenOpen, managerOpen, reloadTemplate]);

  // M4-P4e: Sprung aus einem globalen Chat erst, wenn die Segmente da sind.
  const handledJump = useRef<number | null>(null);
  useEffect(() => {
    if (
      !jumpRequest ||
      loading ||
      handledJump.current === jumpRequest.nonce ||
      jumpRequest.citation.meeting_id !== meetingId
    )
      return;
    handledJump.current = jumpRequest.nonce;
    jumpToCitation(jumpRequest.citation);
    // jumpToCitation liest den aktuellen Stand; ausloesen nur je Anfrage.
  }, [jumpRequest?.nonce, loading, meetingId]);

  // lva#1029: Transkriptstelle aus „Suche und Befehle“, erst wenn die Segmente da sind.
  const handledFind = useRef<number | null>(null);
  const openFindWith = find.openFindWith;
  useEffect(() => {
    if (
      !findRequest ||
      loading ||
      handledFind.current === findRequest.nonce ||
      findRequest.meetingId !== meetingId
    )
      return;
    handledFind.current = findRequest.nonce;
    openFindWith(findRequest.query);
  }, [findRequest, loading, meetingId, openFindWith]);

  // Live mitlesen: Import, Aufnahme und Neu-Transkription schreiben Block
  // fuer Block und melden jeden ueber `meetingEvent`. Ohne diesen Hoerer
  // zeigte die Detailseite nur den Stand beim Oeffnen — wer waehrend der
  // Transkription zusah, sah nichts wachsen (17.09.2026).
  // Der Hoerer steht, bevor die Segmente geladen werden: ein Satz, der
  // dazwischen entsteht, geht so weder beim Laden noch beim Zuhoeren verloren.
  const onMeetingChangeRef = useRef(onMeetingChange);
  onMeetingChangeRef.current = onMeetingChange;
  // lva#522: Zuschneiden ersetzt die WAV-Dateien. Unter Windows laesst sich eine Datei
  // nicht loeschen, solange der Player sie offen haelt: die Player werden vor dem
  // Befehl abgebaut (`playersParked`), danach mit den neuen Pfaden wieder aufgebaut.
  const [playersParked, setPlayersParked] = useState(false);
  const releasePlayers = useCallback(async () => {
    micPlayerRef.current?.stop();
    systemPlayerRef.current?.stop();
    setPlayersParked(true);
    // Der Abbau gibt die Dateien beim naechsten Render frei; das WebView braucht
    // einen Augenblick, bis die Medienpipeline sie wirklich schliesst.
    await new Promise((resolve) => window.setTimeout(resolve, 250));
  }, []);
  const restorePlayers = useCallback(() => setPlayersParked(false), []);
  // Anderer Datensatz: die Player gehören dem neuen.
  useEffect(() => {
    setPlayersParked(false);
  }, [meetingId]);
  // Nach dem Zuschneiden stehen Audiopfade, Dauer und Transkript neu in der Datenbank:
  // Segmente laden und genau diesen Datensatz holen (nicht die ganze Liste). Nur mit dem
  // frischen Datensatz kommen die Player zurück; scheitert das Laden, bleiben sie
  // abgebaut (die alten Pfade gibt es nicht mehr), und ein Hinweis bietet "Erneut laden".
  const reloadAfterTrim = useCallback(async (): Promise<boolean> => {
    void loadSegmentsRef.current();
    try {
      const r = await commands.meetingsGet(meetingId);
      if (r.status === "ok" && r.data) {
        onMeetingChangeRef.current(r.data);
        setPlayersParked(false);
        return true;
      }
    } catch {
      // wie ein Fehlerergebnis behandeln
    }
    return false;
  }, [meetingId]);
  useEffect(() => {
    let active = true;
    const unlisten = listen<[string, boolean]>(
      "meeting-audio-removed",
      ({ payload: [id, revoked] }) => {
        if (!active || id !== meetingId) return;
        if (revoked) {
          revokedId.current = id;
          loadSeq.current += 1;
          liveBuffer.current = null;
          setSegments([]);
          setSpeakers([]);
          setAiSeen(false);
          setExportOpen(false);
          setFollowupOpen(false);
          setPendingDoc(null);
          setDocActions(null);
          setEpochKey((key) => key + 1);
          onCenterTabRef.current("notes");
          onLowerTabRef.current("notes");
        }
        void releasePlayers().then(() => {
          if (active) void reloadAfterTrim();
        });
        notifyMeetingsChanged();
      },
    );
    return () => {
      active = false;
      void unlisten.then((stop) => stop()).catch(() => {});
    };
  }, [meetingId, releasePlayers, reloadAfterTrim]);

  const onTrimmed = useCallback(async () => {
    const attempt = async (): Promise<void> => {
      if (await reloadAfterTrim()) return;
      toast.error(t("meetings.trim.reloadFailed"), {
        duration: 30_000,
        action: {
          label: t("meetings.trim.reload"),
          onClick: () => void attempt(),
        },
      });
    };
    await attempt();
  }, [reloadAfterTrim, t]);
  useEffect(() => {
    setNoSpeech(false);
    let cancelled = false;
    let stateSeq = 0;
    // Genau diesen Datensatz (die Liste endet bei 200). Eine Antwort nach dem
    // Wechsel der Besprechung oder nach einer neueren gilt nicht mehr.
    const ladeDatensatz = async () => {
      const seq = ++stateSeq;
      try {
        const r = await commands.meetingsGet(meetingId);
        if (cancelled || seq !== stateSeq) return;
        if (r.status === "ok" && r.data) onMeetingChangeRef.current(r.data);
      } catch {
        // Der gezeigte Stand bleibt; der nächste Wechsel lädt erneut.
      }
    };
    let unlisten: (() => void) | null = null;
    const listening = events.meetingEvent.listen((e) => {
      const payload = e.payload;
      if (payload.kind === "levels" || payload.meeting_id !== meetingId) return;
      if (payload.kind === "no_speech") {
        setNoSpeech(true);
      } else if (payload.kind === "reset") {
        setNoSpeech(false);
        loadSeq.current += 1;
        liveBuffer.current = null;
        setLoading(false);
        setSegments([]);
        setEpochKey((k) => k + 1);
      } else if (payload.kind === "segments") {
        if (revokedId.current === meetingId) return;
        setNoSpeech(false);
        liveBuffer.current?.push(...payload.appended);
        setSegments((prev) => mergeSegments(prev, payload.appended));
      } else if (payload.kind === "state") {
        // Statusfeld und Dauer/Audio-Pfade kommen aus dem Datensatz; nach
        // ready/failed/cancelled einmal frisch laden, damit Badge und Player
        // stimmen. P8a: auch beim Wechsel nach `processing` (Fortsetzen),
        // U7: und nach `queued` (wieder eingereiht), sonst bleibt der Kopf
        // auf „Abgebrochen“ stehen.
        const finished =
          payload.status === "ready" ||
          payload.status === "failed" ||
          payload.status === "cancelled";
        if (finished) void loadSegmentsRef.current();
        if (
          finished ||
          payload.status === "processing" ||
          payload.status === "queued"
        ) {
          void ladeDatensatz();
        }
      }
    });
    void listening.then(
      (un) => {
        if (cancelled) un();
        else {
          unlisten = un;
          void loadSegmentsRef.current();
          // Die Zeile, aus der geöffnet wurde, kann älter sein als der letzte
          // Statuswechsel (Listenabruf noch unterwegs, Codex zu lva#1365).
          void ladeDatensatz();
        }
      },
      // Ohne Hoerer wenigstens den gespeicherten Stand zeigen.
      () => {
        if (cancelled) return;
        void loadSegmentsRef.current();
        void ladeDatensatz();
      },
    );
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [meetingId]);

  // M3-P3c: Namen, Zusammenführen und Umhängen (auch aus anderen Ansichten):
  // Segmente tragen neue Sprecher, die Sprecherliste neue Labels.
  useEffect(() => {
    const un = events.speakersChanged.listen((e) => {
      if (e.payload.meeting_id !== meetingId) return;
      void commands.meetingsGetSegments(meetingId).then((result) => {
        if (result.status === "ok" && revokedId.current !== meetingId) {
          setSegments([...result.data].sort((a, b) => a.start_ms - b.start_ms));
        }
      });
      void loadSpeakers();
      // Benannte Sprecher sind Teilnehmende (M5-P5d).
      void loadParticipants();
    });
    return () => {
      un.then((f) => f());
    };
  }, [meetingId, loadSpeakers, loadParticipants]);

  // U8: "Mein Name" ersetzt "Ich" im Transkript (Kanal ohne Sprechertrennung);
  // bei getrenntem Mikrofon trägt ihn der Sprecher mit dem größten Anteil, dessen
  // Label das Backend liefert: die Liste wird bei jeder Änderung neu geholt.
  const { getSetting } = useSettings();
  const selfName = (getSetting("meeting_self_name") ?? "").trim();
  useEffect(() => {
    void loadSpeakers();
  }, [selfName, loadSpeakers]);

  /** Nach einer Änderung im Popover: Segmente und Sprecher frisch holen. */
  const onSpeakersChanged = useCallback(() => {
    void commands.meetingsGetSegments(meetingId).then((result) => {
      if (result.status === "ok" && revokedId.current !== meetingId) {
        setSegments([...result.data].sort((a, b) => a.start_ms - b.start_ms));
      }
    });
    void loadSpeakers();
    void loadParticipants();
  }, [meetingId, loadSpeakers, loadParticipants]);

  // Erkannte Sprecher: ohne den ganzen Kanal (#242, Nummer 0), den die
  // Sprechertrennung nicht erkannt hat und der nur in der Protokolltabelle
  // benannt wird.
  const hasDiarizedSpeakers = speakers.some((s) => s.speaker_index !== 0);

  // U8: Namensvorschläge aus dem Gesagten; nie automatisch übernommen.
  const nameHints = useNameSuggestions(
    meetingId,
    speakers,
    !growing && !loading && hasDiarizedSpeakers,
  );

  // Aendert sich die Hoehe der Liste (Fortschrittsblock waechst, Fenster wird
  // kleiner), bleibt ein mitlaufendes Transkript am Ende. Die Liste fuellt die
  // Resthoehe ihrer Spalte und hat keine feste Hoehe mehr, die das verhinderte.
  const keepAtEnd = useRef(false);
  keepAtEnd.current = growing && autoScroll && following;
  const hasList = !loading && segments.length > 0;
  useEffect(() => {
    const el = transcriptRef.current;
    if (!el || !slots.content || !hasList) return;
    const observer = new ResizeObserver(() => {
      if (keepAtEnd.current) el.scrollTop = el.scrollHeight;
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [slots.content, hasList]);

  /** Neuer Titel aus dem Kopf: Fehlertext oder `null`. */
  const renameTo = async (next: string): Promise<string | null> => {
    const result = await commands.meetingsRename(meetingId, next);
    if (result.status === "error") {
      return translateMeetingError(result.error, t);
    }
    onMeetingChange({ ...meeting, title: next });
    return null;
  };

  // F2 benennt um, solange kein Eingabefeld den Fokus hat.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "F2" || e.defaultPrevented) return;
      // Hinter einem offenen Dialog nichts umbenennen.
      if (document.querySelector('[role="dialog"][aria-modal="true"]')) return;
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.isContentEditable ||
          ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName))
      ) {
        return;
      }
      e.preventDefault();
      setRenameNonce((n) => n + 1);
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  const loadFolders = useCallback(async () => {
    const [all, mine] = await Promise.all([
      commands.meetingFoldersList(),
      commands.meetingsGetFolders(meetingId),
    ]);
    if (all.status === "ok") setAllFolders(all.data ?? []);
    if (mine.status === "ok") setMeetingFolderIds(mine.data ?? []);
  }, [meetingId]);
  useEffect(() => {
    void loadFolders();
  }, [loadFolders]);
  const meetingFolders = allFolders.filter((folder) =>
    meetingFolderIds.includes(folder.id),
  );
  const projectNames = meetingFolders.map((folder) => folder.name);

  const confirmDelete = async () => {
    setDeleteOpen(false);
    const result = await commands.meetingsDelete(meetingId);
    if (result.status === "error") {
      toast.error(deleteErrorText(result.error, t));
      return;
    }
    discardNotesDraft(meetingId);
    notifyMeetingsChanged();
    onDeleted?.(meetingId);
  };

  /** KI-Notizen bzw. Protokoll neu erzeugen: Reiter zeigen, dann starten. */
  const regenerateNotes = (choice?: DocBasisChoice) => {
    onLowerTab("ai");
    setCenterTab("minutes");
    // G5: Grundlage = aktive Fassung, Sprache = letzte Wahl bzw. die der App (ohne Dialog).
    const basis = toDocBasis(choice ?? initialDocBasisChoice(i18n.language));
    void commands.meetingNotesEnhance(meetingId, null, basis).then((result) => {
      if (result.status === "error" && result.error !== "stopped") {
        const text = enhanceErrorText(result.error);
        toast.error(t(text.key, text.params));
      }
    });
  };
  const regenerateGuard = useRegenerateGuard();
  const regenerateMinutes = async (choice?: DocBasisChoice) => {
    onLowerTab("notes");
    setCenterTab("minutes");
    // Von Hand bearbeitetes Protokoll: erst fragen (die Version bleibt erhalten).
    if (!(await regenerateGuard.confirm(meetingId, "minutes"))) return;
    const basis = toDocBasis(choice ?? initialDocBasisChoice(i18n.language));
    void commands
      .meetingsGenerateMinutes(meetingId, null, basis)
      .then((result) => {
        if (result.status === "error") {
          const code = minutesErrorCode(result.error);
          if (code === "minutes_busy" || code === "minutes_cancelled") return;
          toast.error(
            t(`meetings.minutes.errors.${code}`, {
              error: minutesErrorDetail(result.error),
              defaultValue: result.error,
            }),
          );
        }
      });
  };
  // Der Dialog "Neu erzeugen mit Vorlage" merkt sich die Wahl der Fassung und Sprache
  // bis zum Schliessen; die Sprache wird beim Erzeugen als letzte Wahl gemerkt.
  const [regenChoice, setRegenChoice] = useState<DocBasisChoice>(() =>
    initialDocBasisChoice(i18n.language),
  );
  const generateWithChoice = (kind: "notes" | "minutes") => {
    setRegenOpen(false);
    storeOutputLanguage(regenChoice.outputLanguage);
    if (kind === "notes") regenerateNotes(regenChoice);
    else void regenerateMinutes(regenChoice);
  };

  /**
   * Steht auf jeder Zeile dieselbe Quelle, unterscheidet die Spalte nichts
   * und kostet nur Platz und Aufmerksamkeit. Erst wenn Mikrofon und
   * Gegenseite getrennt vorliegen, traegt sie eine Information.
   */
  const hasSpeakers = segments.some((s) => s.speaker_index !== null);
  const showChannels =
    hasSpeakers || new Set(segments.map((s) => s.channel)).size > 1;

  /** Wer spricht: der Sprechername (oder "Gegenseite 2"), sonst der Kanal. */
  const speakerOf = (segment: StoredSegment) =>
    segment.speaker_index === null
      ? undefined
      : speakers.find(
          (s) =>
            s.channel === segment.channel &&
            s.speaker_index === segment.speaker_index,
        );
  /** Kanalname ohne Sprechertrennung; "Ich" trägt, wenn gesetzt, "Mein Name". */
  const channelLabel = (channel: number) => {
    // #242: der ganze Kanal ("Aufnahme") kann einen Namen tragen.
    const whole = speakers.find(
      (s) => s.channel === channel && s.speaker_index === 0,
    );
    if (whole?.display_name) return whole.display_name;
    return channel === 0 && selfName !== ""
      ? selfName
      : t(channelLabelKey(channel, meeting.source));
  };
  const whoLabel = (segment: StoredSegment) =>
    speakerOf(segment)?.label ?? channelLabel(segment.channel);

  /** `withMeta` false liefert den blanken Text — ohne Zeitstempel, ohne
   *  Quelle, mit Leerzeile zwischen den Abschnitten, damit er sich als
   *  Fliesstext weiterverwenden laesst. */
  const transcriptText = (withMeta: boolean) =>
    segments
      .map((s) => {
        if (!withMeta) return s.text;
        const who = showChannels ? `${whoLabel(s)} ` : ``;
        return `${who}[${formatMmSs(s.start_ms)}]: ${s.text}`;
      })
      .join(withMeta ? "\n" : "\n\n");

  const copyTranscript = async (withMeta: boolean) => {
    try {
      await navigator.clipboard.writeText(transcriptText(withMeta));
      setCopied(withMeta ? "meta" : "plain");
      setTimeout(() => setCopied(null), 2000);
    } catch (e) {
      setTranscriptError(String(e));
    }
  };

  const exportTranscript = async () => {
    setTranscriptError(null);
    const target = await save({
      defaultPath: `${meetingTitle || "transkript"}.docx`,
      filters: [
        { name: "Word", extensions: ["docx"] },
        { name: "Text", extensions: ["txt"] },
        { name: "Markdown", extensions: ["md"] },
      ],
    });
    if (typeof target !== "string") return;
    // Wie beim Protokoll: geschrieben wird im Backend, weil das fs-Plugin
    // nur $APPDATA zulaesst. Der Sprecher steht fett vor seinem Beitrag,
    // damit die Word-Fassung als Mitschrift lesbar ist und nicht als Liste.
    const body = segments
      .map((s) => `**${whoLabel(s)} [${formatMmSs(s.start_ms)}]:** ${s.text}`)
      .join("\n\n");
    const result = await commands.meetingsExportDocument(target, body);
    if (result.status !== "ok") {
      setTranscriptError(result.error);
    }
  };

  const startEdit = (segment: StoredSegment) => {
    setEditingIndex(segment.segment_index);
    setEditText(segment.text);
  };

  const cancelEdit = () => {
    setEditingIndex(null);
    setEditText("");
  };

  const saveEdit = async (segmentIndex: number) => {
    setSaving(true);
    const result = await commands.meetingsUpdateSegment(
      meetingId,
      segmentIndex,
      editText,
    );
    setSaving(false);
    if (result.status === "ok") {
      setSegments((prev) =>
        prev.map((s) =>
          s.segment_index === segmentIndex ? { ...s, text: editText } : s,
        ),
      );
      setEditingIndex(null);
      setEditText("");
    } else {
      // Die Eingabe bleibt offen; ohne Meldung wirkte das wie ein Haenger (#15).
      toast.error(translateMeetingError(result.error, t));
    }
  };

  /** D4: Folienerkennung starten; Fortschritt, Pause und Stopp zeigt die Auftragsleiste. */
  const detectSlides = async () => {
    slidesStartedHere.current = true;
    const result = await startSlideDetection(meetingId);
    if (result.status === "error") {
      slidesStartedHere.current = false;
      toast.error(t(slidesErrorKey(result.error)));
    }
  };

  /** D4: Klick auf eine Folie oder Marke: im Audio an die Stelle springen. */
  const seekSlide = (ms: number) => {
    if (player.canSeek) player.seek(ms);
  };
  // D5: Sprung zu einer Folie, auf die ein Beleg zeigt (Protokoll `[F7]`, KI-Notizen, Chat,
  // Herkunft): Reiter Folien, Folie markieren, im Audio an ihre erste Sichtung. Sind die
  // Folien noch nicht gelesen (Sprung aus dem globalen Chat), wartet der Sprung darauf;
  // gibt es die Folie nach dem Lesen nicht, verfaellt er.
  useEffect(() => {
    if (!slideJump) return;
    const slide = slideById(slides, slideJump.id);
    if (slide) {
      setSlideJump(null);
      setCenterTab("slides");
      setActiveSlideId(slide.id);
      if (slide.hidden) setSlideViewerId(slide.id);
      if (player.canSeek) player.seek(slideStartMs(slide));
    } else if (slidesState.loaded) {
      setSlideJump(null);
    }
    // Der Player und der Reiter werden beim Ausloesen gelesen, nicht beobachtet.
  }, [slideJump, slides, slidesState.loaded]);
  const canSeek = player.canSeek;
  const slideRefs = useMemo<SlideRefs>(
    () => ({
      known: (number) => slideByNumber(slides, number) !== null,
      onOpen: (number) => {
        const slide = slideByNumber(slides, number);
        if (slide) setSlideJump({ id: slide.id });
      },
      // lva#1026: Zeitmarke im Protokoll spielt ab dieser Stelle (öffnet die Leiste).
      onTime: canSeek ? (ms) => playerRef.current.seek(ms) : undefined,
    }),
    [slides, canSeek],
  );
  const slideStartMsOf = (number: number): number | null => {
    const slide = slideByNumber(slides, number);
    return slide ? slideStartMs(slide) : null;
  };
  const hideSlide = async (slideId: string, hidden: boolean) => {
    const error = await slidesState.setHidden(slideId, hidden);
    if (error) toast.error(t(slidesErrorKey(error)));
  };
  // Die Grossansicht blaettert durch die sichtbaren Folien (und die gezeigte).
  const viewerSlides = slides
    .filter((s) => !s.hidden || s.id === slideViewerId)
    .sort((a, b) => a.number - b.number);

  /** Symbolzeile (Bedienspalte) oder die Menues im Kopf (schmal: mit allen Aktionen). */
  const actions = (mode: "toolbar" | "menu" | "menu-all") => (
    <MeetingActions
      mode={mode}
      hasSegments={segments.length > 0}
      hasSpeakers={hasDiarizedSpeakers}
      hasAudio={hasAudio}
      canDetectSlides={canDetectSlides(meeting)}
      onDetectSlides={() => void detectSlides()}
      canAppendAudio={canAppendAudio(meeting) && partsInfo.append_to === null}
      onAppendAudio={() => void appendAudio.pick()}
      busy={
        live ||
        meeting.status === "processing" ||
        meeting.status === "queued" ||
        jobProgress !== undefined
      }
      live={live}
      onPlayback={() => playback.show()}
      doc={docActions}
      onCompare={
        variants.length >= 2 ? () => setCenterTab("compare") : undefined
      }
      onDocPending={(action) => {
        setPendingDoc(action);
        onLowerTab("notes");
        setCenterTab("minutes");
      }}
      docIsMinutes={readDocType() === PROTOCOL_KEY}
      chatOpen={chatOpen}
      copied={copied === "meta"}
      onExport={() => setExportOpen(true)}
      onFollowup={() => setFollowupOpen(true)}
      onCopy={() => void copyTranscript(true)}
      onPeople={() => setPeopleOpen(true)}
      onChatToggle={onChatToggle}
      onRetranscribe={() => {
        setRetranscribeInitial(null);
        setRetranscribeOpen(true);
      }}
      onTrim={() => setTrimOpen(true)}
      onTranslate={() => setTranslateOpen(true)}
      onRegenNotes={() => regenerateNotes()}
      onRegenMinutes={() => void regenerateMinutes()}
      onTemplate={() => setTemplateOpen(true)}
      onManageTemplates={() => setManagerOpen(true)}
      onRegenWithTemplate={() => setRegenOpen(true)}
      onSpeakers={() => setSpeakersOpen(true)}
      onRename={() => setRenameNonce((n) => n + 1)}
      onMove={() => setMoveOpen(true)}
      onCopyPlain={() => void copyTranscript(false)}
      onExportTranscript={() => void exportTranscript()}
      onDetails={() => setDetailsOpen(true)}
      onDelete={() => setDeleteOpen(true)}
    />
  );

  // lva#1023: die Vorlage steht im Reiter Protokoll als Umschalter (vorher Chip im Kopf);
  // wählen, verwalten und neu erzeugen sind dieselben Dialoge wie im Menü „Mehr“.
  const templateSwitch = (
    <ActionMenu
      labeled={{ labelClassName: "max-w-[16rem] truncate", size: "sm" }}
      trigger={{
        icon: LayoutTemplate,
        label: templateInfo.templateName
          ? t("meetings.header.template", { name: templateInfo.templateName })
          : t("meetings.header.templateMenu"),
        description: t("meetings.header.templateHint"),
        testId: "template-chip",
      }}
      menuLabel={t("meetings.header.templateMenu")}
      widthClass="w-72"
      items={[
        {
          id: "choose",
          label: t("meetings.actions.template"),
          icon: LayoutTemplate,
          onSelect: () => setTemplateOpen(true),
          testId: "minutes-template-choose",
        },
        {
          id: "manage",
          label: t("meetings.templates.manage"),
          icon: Library,
          onSelect: () => setManagerOpen(true),
          testId: "minutes-template-manage",
        },
        {
          id: "regen",
          label: t("meetings.actions.regenWithTemplate"),
          icon: Sparkles,
          onSelect: () => setRegenOpen(true),
          disabled:
            segments.length === 0 ||
            live ||
            meeting.status === "processing" ||
            meeting.status === "queued" ||
            jobProgress !== undefined,
          testId: "minutes-template-regen",
        },
      ]}
    />
  );

  // U7: aus der Warteschlange genommen, bevor sie begann: nur die Quelldatei ist
  // da, "Fortsetzen" stellt sie wieder hinten an.
  const notStarted =
    meeting.status === "cancelled" &&
    meeting.source === "import" &&
    !!meeting.source_path &&
    !meeting.mic_audio_path &&
    !meeting.system_audio_path &&
    !loading &&
    segments.length === 0;

  const partStarts = partStartsBySegment(segments, partsInfo.parts);
  // Ab 100 Minuten ist die Zeitmarke breiter (z. B. 221:30).
  const longTimeline =
    (segments[segments.length - 1]?.start_ms ?? 0) >= 6_000_000;

  /** Transkript (Reiter in der Mitte): Werkzeugzeilen fest, die Liste scrollt. */
  const activeVariant = variants.find((v) => v.active) ?? null;
  const chooseVariant = async (id: string) => {
    const result = await commands.transcriptVariantActivate(id);
    if (result.status !== "ok") {
      setTranscriptError(translateVariantError(result.error, t));
      return;
    }
    setTranscriptError(null);
    await loadSegments();
  };
  const showChip =
    variants.length > 1 || (youtube.source !== null && variants.length > 0);

  /**
   * Leeres Transkript: die Zeitangabe der Live-Ansicht gilt nur, solange wirklich
   * aufgenommen wird. Eine YouTube-Besprechung ohne Aufnahme verweist auf das
   * Mitschreiben beim Abspielen (#537); alles andere bekommt einen Text ohne
   * Zeitversprechen.
   */
  const emptyTranscriptText = emptyEntry
    ? t("meetings.empty.transcriptEmpty")
    : live
      ? t("meetings.live.empty")
      : meeting.source === YOUTUBE_SOURCE && !growing && !hasAudio
        ? t("meetings.live.emptyYoutube")
        : transcribing
          ? t("meetings.live.emptyProcessing")
          : t("meetings.live.emptyNeutral");

  /** Fassungs-Chip: gilt fuer Transkript und Vergleich, deshalb ueber beiden Reitern. */
  const variantRow = showChip && (
    <div className="flex shrink-0 flex-wrap items-center gap-2">
      <VariantChip
        variants={variants}
        disabled={growing}
        onActivate={(v) => void chooseVariant(v.id)}
        onCompare={() => setCenterTab("compare")}
        extraItems={[
          {
            label: t("meetings.actions.translate"),
            disabled: growing,
            onSelect: () => setTranslateOpen(true),
          },
        ]}
      />
    </div>
  );

  const transcriptPart = (
    <>
      {youtube.source && (
        <YoutubeTranscriptTools
          meetingId={meetingId}
          busy={growing}
          hasTranscript={segments.length > 0}
          hasAudio={hasAudio}
          onChanged={() => loadSegments()}
          onCaptureStarted={(started) => {
            // Der Eintrag ist jetzt eine laufende Aufnahme: die Seite zeigt sie
            // sofort (Status, Live-Ansicht), ohne auf die Liste zu warten.
            onMeetingChange(started);
            return youtube.playFromStart();
          }}
        />
      )}
      {growing && (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <label className="flex cursor-pointer items-center gap-2 text-xs text-text/80">
            <input
              type="checkbox"
              data-testid="autoscroll-toggle"
              checked={autoScroll}
              onChange={(e) => {
                setAutoScrollPref(e.target.checked ? "on" : "off");
                // Der Schalter selbst holt das Mitscrollen zurueck.
                if (e.target.checked) setFollowing(true);
              }}
            />
            {t("meetings.detail.autoscroll")}
          </label>
          {autoScroll && !following && (
            <span
              className="text-xs text-text/50"
              data-testid="autoscroll-paused"
            >
              {t("meetings.detail.autoscrollPaused")}
            </span>
          )}
        </div>
      )}
      {transcriptError && (
        <p className="text-sm text-red-400">{transcriptError}</p>
      )}
      <SpeakerSuggestionHints
        meetingId={meetingId}
        suggestions={nameHints.list}
        speakers={speakers}
        onDismiss={(s) => void nameHints.dismiss(s)}
        onAccepted={onSpeakersChanged}
        onSeek={player.canSeek ? player.seek : undefined}
      />
      {speakerNotices.length > 0 && (
        <ul
          className="space-y-0.5 text-xs text-text/50"
          data-testid="speaker-notices"
        >
          {speakerNotices.map((code) => (
            <li key={code} data-notice={code}>
              {t(`meetings.speakers.notices.${code}`, {
                defaultValue: code,
              })}
              {code === "model_missing" && (
                <span className="block mt-1">
                  <DiarizationModelButton inline />
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
      {loading ? (
        <p className="text-sm text-text/60 text-center py-3">
          {t("meetings.list.loading")}
        </p>
      ) : segments.length === 0 &&
        !growing &&
        !emptyEntry &&
        (noSpeech ||
          ((meeting.source === "live" || meeting.source === "import") &&
            meeting.status === "ready" &&
            hasAudio)) ? (
        <div className="space-y-2" data-testid="no-speech">
          <Alert variant="info">{t("meetings.noSpeech.text")}</Alert>
          <Button
            variant="secondary"
            size="sm"
            data-testid="no-speech-choose-mic"
            onClick={() => openSettingsTab("input", "microphone")}
          >
            {t("meetings.record.health.chooseMic")}
          </Button>
        </div>
      ) : segments.length === 0 ? (
        <p className="text-sm text-text/60">{emptyTranscriptText}</p>
      ) : (
        <ProvenanceArea
          subject={{
            type: "transcript",
            meetingId,
            variantId: activeVariant?.id ?? null,
          }}
          testId="prov-area-transcript"
          className="relative flex min-h-0 flex-1 flex-col"
          onOpenSlide={(id) => setSlideJump({ id })}
        >
          <div
            ref={transcriptRef}
            data-testid="transcript-scroll"
            onScroll={onTranscriptScroll}
            className="min-h-0 flex-1 space-y-2 overflow-y-auto"
          >
            {segments.map((segment) => (
              <React.Fragment key={segment.segment_index}>
                {partStarts.get(segment.segment_index) && (
                  <PartDivider
                    part={partStarts.get(segment.segment_index)!}
                    onSeek={
                      player.canSeek ? (ms) => player.seek(ms) : undefined
                    }
                  />
                )}
                {slideMarksBySegment.get(segment.segment_index)?.map((mark) => (
                  <SlideMarkRow
                    key={`${mark.slideId}-${mark.startMs}`}
                    mark={mark}
                    active={mark.slideId === activeSlideId}
                    onOpen={setSlideViewerId}
                  />
                ))}
                <div
                  data-segment-index={segment.segment_index}
                  data-highlighted={
                    highlightIndex === segment.segment_index
                      ? "true"
                      : undefined
                  }
                  data-playing={
                    playingIndex === segment.segment_index ? "true" : undefined
                  }
                  onClick={(event) => onRowClick(event, segment)}
                  className={`flex gap-2 items-start text-sm group rounded-md px-1 -mx-1 transition-colors ${
                    highlightIndex === segment.segment_index
                      ? "bg-logo-primary/25 ring-1 ring-logo-primary/50"
                      : playingIndex === segment.segment_index
                        ? "bg-logo-primary/15"
                        : ""
                  } ${player.canSeek && editingIndex !== segment.segment_index ? "cursor-pointer" : ""}`}
                >
                  {player.canSeek ? (
                    <button
                      type="button"
                      data-act="seek"
                      data-seek-ms={segment.start_ms}
                      onClick={() =>
                        player.seek(segment.start_ms, segment.channel)
                      }
                      title={t("meetings.detail.playFrom")}
                      className={`text-xs text-text/60 ${longTimeline ? "w-12" : "w-10"} shrink-0 pt-0.5 text-left tabular-nums hover:text-logo-primary hover:underline cursor-pointer`}
                    >
                      {formatMmSs(segment.start_ms)}
                    </button>
                  ) : (
                    <span
                      className={`text-xs text-text/60 ${longTimeline ? "w-12" : "w-10"} shrink-0 pt-0.5`}
                    >
                      {formatMmSs(segment.start_ms)}
                    </span>
                  )}
                  {showChannels && (
                    <span
                      className={`text-xs text-text/50 shrink-0 pt-0.5 truncate ${
                        hasSpeakers ? "w-24" : "w-16"
                      }`}
                      title={whoLabel(segment)}
                    >
                      {speakerOf(segment) ? (
                        <SpeakerPopover
                          meetingId={meetingId}
                          segment={segment}
                          speaker={speakerOf(segment)!}
                          speakers={speakers}
                          epoch={segmentEpoch}
                          onChanged={onSpeakersChanged}
                          suggestion={nameHints.forSpeaker(
                            segment.channel,
                            segment.speaker_index!,
                          )}
                          onDismissSuggestion={(s) => void nameHints.dismiss(s)}
                          className="max-w-full"
                        />
                      ) : (
                        channelLabel(segment.channel)
                      )}
                    </span>
                  )}
                  {editingIndex === segment.segment_index ? (
                    <div className="flex-1 space-y-1">
                      <Textarea
                        value={editText}
                        onChange={(e) => setEditText(e.target.value)}
                        rows={2}
                        className="w-full"
                        autoFocus
                      />
                      <div className="flex gap-2">
                        <Button
                          size="sm"
                          onClick={() => saveEdit(segment.segment_index)}
                          disabled={saving}
                        >
                          {t("meetings.detail.save")}
                        </Button>
                        <Button
                          size="sm"
                          variant="secondary"
                          onClick={cancelEdit}
                        >
                          {t("meetings.detail.cancel")}
                        </Button>
                      </div>
                    </div>
                  ) : (
                    <>
                      {/* lva#1026: der Text lässt sich auswählen (die App sperrt das
                          sonst); eine Auswahl springt nicht (`onRowClick`).
                          Y5: ohne Wort-Zwischenereignis markiert die letzte gespeicherte
                          Live-Zeile den vorlaeufigen Stand der Aufnahme. */}
                      <p
                        data-testid={live && segment === segments[segments.length - 1] ? "live-provisional" : undefined}
                        className={`${live && segment === segments[segments.length - 1] ? "text-text/60" : "text-text/90"} break-words flex-1 select-text`}
                      >
                        {live && segment === segments[segments.length - 1] && (
                          <span className="mb-1 block text-xs">{t("meetings.capsule.provisional")}</span>
                        )}
                        <FindMarks
                          store={find.store}
                          segment={segment.segment_index}
                          text={segment.text}
                        />
                      </p>
                      {!live && (
                        <button
                          type="button"
                          onClick={() => startEdit(segment)}
                          title={t("meetings.detail.editSegment")}
                          className="opacity-0 group-hover:opacity-100 p-1 rounded-md text-text/50 hover:text-logo-primary cursor-pointer shrink-0"
                        >
                          <Pencil width={14} height={14} />
                        </button>
                      )}
                    </>
                  )}
                </div>
              </React.Fragment>
            ))}
          </div>
          {growing && !following && (
            <Button
              size="sm"
              variant="secondary"
              className="absolute bottom-2 end-3 shadow-md"
              data-testid="follow-live"
              onClick={toLiveEnd}
            >
              <ArrowDown width={14} height={14} aria-hidden="true" />
              {t("meetings.detail.toLiveEnd")}
            </Button>
          )}
        </ProvenanceArea>
      )}
    </>
  );

  /** Metadaten gespeichert (Dialog oder Teilnehmenden-Popover): alles neu lesen. */
  const onMetadataSaved = (saved: Meeting) => {
    // U7: neue Metadaten uebernehmen, Teilnehmende und Projekte neu lesen,
    // die Liste (Titel, Datum, Suche) neu laden.
    onMeetingChange(saved);
    void loadParticipants();
    void loadFolders();
    notifyMeetingsChanged();
  };

  /** Kopf der Besprechung samt Reitern (Transkript, Protokoll) und deren Inhalt (Mitte). */
  const contentPart = (
    <>
      {meeting.audio_retention_until === 0 && (
        <p role="alert">{t("meetings.audioDeleteFailed")}</p>
      )}
      {youtube.panel}
      <MeetingHeader
        meeting={meeting}
        progress={jobProgress}
        queue={queuePosition}
        participantsSlot={
          <ParticipantsPopover
            meeting={meeting}
            participants={participants}
            speakers={speakers}
            onSaved={onMetadataSaved}
            onSpeakersChanged={onSpeakersChanged}
            onFilter={(person) => onPersonFilter?.(person)}
            onAsk={(person) => onPersonAsk?.(person)}
            onManage={() => setPeopleOpen(true)}
            onNameSpeakers={
              hasDiarizedSpeakers ? () => setSpeakersOpen(true) : undefined
            }
          />
        }
        languageSlot={
          <LanguageChip
            meetingId={meetingId}
            info={languageInfo}
            onInfo={setLanguageInfo}
            hasTranscript={segments.length > 0}
            hasAudio={hasAudio}
            busy={growing || jobProgress !== undefined}
            onRetranscribe={(request) => {
              setRetranscribeInitial(request);
              setRetranscribeOpen(true);
            }}
            onTranslate={() => setTranslateOpen(true)}
          />
        }
        projectNames={projectNames}
        projectFolder={meetingFolders[0]}
        onRename={renameTo}
        renameNonce={renameNonce}
        onOpenDetails={() => setDetailsOpen(true)}
        onOpenProjects={() => setMoveOpen(true)}
        tabs={centerTabs}
        tab={centerTab}
        onTab={(id) => {
          if (isCenterTab(id)) {
            if (id === "minutes") onLowerTab("notes");
            setCenterTab(id);
          }
        }}
        tabsLabel={t("meetings.layout.contentTabs")}
        tabsEnd={
          segments.length > 0 ? (
            <FindToggle
              open={find.open}
              onToggle={find.toggleFind}
              keyLabel={findKeyLabel}
              keyAria={FIND_KEY_ARIA}
              testId={FIND_TRIGGER_TESTID}
            />
          ) : undefined
        }
        actions={actions("menu-all")}
        partsSlot={
          <PartsTrigger
            info={partsInfo}
            variant="chip"
            onOpen={() => setPartsOpen(true)}
          />
        }
        autoEdit={autoRename}
        onAutoEditStarted={onAutoRenameStarted}
      />
      {/* lva#1025: unter dem Reiterband, nur solange etwas läuft oder wartet. */}
      <ProgressLine
        meetingId={meetingId}
        progress={jobProgress}
        place={queuePosition}
        heldForRecording={held}
        queue={importQueue}
      />

      <PartsTrigger
        info={partsInfo}
        variant="row"
        onOpen={() => setPartsOpen(true)}
      />
      <PartsDialog
        open={partsOpen}
        onOpenChange={setPartsOpen}
        meetingId={meetingId}
        info={partsInfo}
        onSeek={player.canSeek ? (ms) => player.seek(ms) : undefined}
        onChanged={() => void reloadParts()}
      />
      {appendAudio.dialog}
      {partsInfo.append_to && (
        <AppendNotice
          meetingId={meetingId}
          target={partsInfo.append_to}
          onChanged={() => void reloadParts()}
        />
      )}

      {emptyEntry && fill && (
        <EmptyStartCard
          onRecord={fill.record}
          onImport={fill.importFile}
          onLink={fill.link}
          recordDisabled={fill.recordDisabled}
          importDisabled={fill.importDisabled}
        />
      )}

      {meeting.status === "cancelled" && !jobProgress && (
        <div
          data-testid="cancelled-panel"
          className="space-y-2 rounded-md border border-mid-gray/20 px-3 py-2"
        >
          <p className="text-sm font-medium">
            {notStarted
              ? t("meetings.queue.removedTitle")
              : t("meetings.progress.cancelledTitle")}
          </p>
          <p className="text-xs text-text/70">
            {notStarted
              ? t("meetings.queue.removedBody")
              : t("meetings.progress.cancelledBody", {
                  count: segments.length,
                })}
          </p>
          {(hasAudio || notStarted) && (
            <Button
              size="sm"
              variant="secondary"
              data-testid="job-continue"
              onClick={() => void continueProcessing()}
              disabled={continuing}
            >
              {notStarted
                ? t("meetings.queue.requeue")
                : t("meetings.progress.continue")}
            </Button>
          )}
          {continueError && (
            <p
              className="text-sm text-red-400"
              data-testid="job-continue-error"
            >
              {continueError}
            </p>
          )}
        </div>
      )}

      {(centerTab === "transcript" || centerTab === "compare") && variantRow}

      {/* Das Transkript bleibt eingehaengt und wird nur verborgen: ein
          Live-Transkript sammelt Saetze, die Liste behaelt ihre Stelle. */}
      <div
        role="tabpanel"
        data-testid="mid-panel-transcript"
        hidden={centerTab !== "transcript"}
        className={
          centerTab === "transcript"
            ? "flex min-h-[5rem] min-w-0 flex-1 flex-col gap-2"
            : "hidden"
        }
      >
        {find.open && <FindBar find={find} scrollRef={transcriptRef} />}
        {transcriptPart}
      </div>
      <div
        role="tabpanel"
        data-testid="mid-panel-notes"
        aria-label={t("meetings.sheet.myNotes")}
        hidden={centerTab !== "notes"}
        className={centerTab === "notes" ? "relative min-h-0 flex-1 overflow-hidden" : "hidden"}
      >
        <div ref={notesRef} className="h-full overflow-y-auto">
          <MyNotesView meeting={meeting} live={live} compact={compact} />
        </div>
        <div
          ref={onPrepSlot}
          data-testid="meeting-prep-slot"
          aria-live="polite"
          className="pointer-events-none absolute inset-x-2 top-2 z-10"
        />
      </div>
      <div hidden={centerTab !== "minutes"} className={centerTab === "minutes" ? "flex min-h-0 flex-1 flex-col" : "hidden"}>
        <TabList
          compact
          tabs={[
            { id: "notes", label: t("meetings.sheet.document") },
            { id: "ai", label: t("meetings.notes.view.ai") },
          ]}
          value={notesTab}
          onChange={(id) => {
            onLowerTab(id);
            setCenterTab("minutes");
          }}
          ariaLabel={t("meetings.sheet.protocolViews")}
          className="shrink-0"
        />
        <div hidden={notesTab === "ai"} className={notesTab === "ai" ? "hidden" : "flex min-h-0 flex-1 flex-col"}>
          {centerTab === "minutes" && notesTab !== "ai" && (
            <div
              role="tabpanel"
              data-testid="mid-panel-minutes"
              className="min-h-[5rem] min-w-0 flex-1 overflow-y-auto"
            >
              <DocumentsPanel
                meetingId={meetingId}
                meetingTitle={meetingTitle}
                slideRefs={slideRefs}
                onOpenSlide={(id) => setSlideJump({ id })}
                onFollowup={() => setFollowupOpen(true)}
                onDocActions={setDocActions}
                templateSwitch={templateSwitch}
                speakerTable={
                  <SpeakerSharesTable
                    meetingId={meetingId}
                    speakers={speakers}
                    segments={segments}
                    player={player}
                    onChanged={onSpeakersChanged}
                    onJump={jumpToSource}
                  />
                }
              />
            </div>
          )}
        </div>
        <div ref={aiNotesRef} hidden={notesTab !== "ai"} className={notesTab === "ai" ? "min-h-0 flex-1 overflow-y-auto" : "hidden"}>
          {(aiSeen || notesTab === "ai") && <ProvenanceArea
            subject={{ type: "document", meetingId, docKind: "enhanced_notes" }}
            testId="prov-area-ai"
            onOpenSlide={(id) => setSlideJump({ id })}
          >
            <EnhancedNotesView
              meeting={meeting}
              segments={segments}
              epochKey={epochKey}
              hasAudio={hasAudio}
              onJumpToSource={jumpToSource}
              slideStartMsOf={slideStartMsOf}
              onJumpToSlide={(number) => {
                const slide = slideByNumber(slides, number);
                if (slide) setSlideJump({ id: slide.id });
              }}
            />
          </ProvenanceArea>}
        </div>
      </div>
      {centerTab === "slides" && (
        <div
          role="tabpanel"
          data-testid="mid-panel-slides"
          className="flex min-h-[5rem] min-w-0 flex-1 flex-col"
        >
          <SlidesPanel
            slides={slides}
            imageUrl={slidesState.imageUrl}
            activeId={activeSlideId}
            canSeek={player.canSeek}
            onSeek={seekSlide}
            onHide={(id, hidden) => void hideSlide(id, hidden)}
            onOpen={setSlideViewerId}
          />
        </div>
      )}
      {centerTab === "compare" && (
        <div
          role="tabpanel"
          data-testid="mid-panel-compare"
          className="min-h-[5rem] min-w-0 flex-1 overflow-y-auto"
        >
          <CompareView
            meetingId={meetingId}
            variants={variants}
            onActivated={() => loadSegments()}
            onMerged={() => reloadVariants()}
          />
        </div>
      )}
    </>
  );

  /** lva#1024: nur die Audioquellen; bedient wird ausschliesslich die Wiedergabe-Leiste. */
  const controlsPart = (
    <div hidden aria-hidden="true" data-testid="meeting-audio-sources">
      {hasAudio && !live && !playersParked && (
        <AudioPlayerGroup>
          {meeting.mic_audio_path && (
            <div data-testid="rec-player">
              <AudioPlayer
                dense
                label={
                  meeting.system_audio_path
                    ? meeting.source === "import"
                      ? t("meetings.meta.audioImport")
                      : t("meetings.live.me")
                    : undefined
                }
                controlRef={micControl}
                onTimeChange={onPlayTime}
                src={convertFileSrc(meeting.mic_audio_path, "asset")}
                className="w-full"
              />
            </div>
          )}
          {meeting.system_audio_path && (
            <div data-testid="rec-player-system">
              <AudioPlayer
                dense
                label={
                  meeting.mic_audio_path ? t("meetings.live.remote") : undefined
                }
                controlRef={systemControl}
                src={convertFileSrc(meeting.system_audio_path, "asset")}
                className="w-full"
              />
            </div>
          )}
        </AudioPlayerGroup>
      )}
    </div>
  );

  // Die Teile wandern per Portal in ihre Bereiche der Aufnahmen-Seite; der
  // Zustand (Segmente, Player, Auswahl) bleibt hier an einer Stelle.
  return (
    <>
      {slots.content && createPortal(contentPart, slots.content)}
      {controlsPart}
      {slots.dock &&
        createPortal(
          <PlayDock
            playback={playback}
            labels={{
              mic:
                meeting.source === "import"
                  ? t("meetings.meta.audioImport")
                  : t("meetings.live.me"),
              system: t("meetings.live.remote"),
            }}
          />,
          slots.dock,
        )}
      <SlideViewer
        slides={viewerSlides}
        total={slides.length}
        slideId={slideViewerId}
        imageUrl={slidesState.imageUrl}
        canSeek={player.canSeek}
        onClose={() => setSlideViewerId(null)}
        onNavigate={setSlideViewerId}
        onSeek={seekSlide}
        onHide={(id, hidden) => void hideSlide(id, hidden)}
      />
      <MeetingExportDialog
        open={exportOpen}
        onOpenChange={setExportOpen}
        meetingId={meetingId}
        meetingTitle={meetingTitle}
      />
      <FollowupDialog
        open={followupOpen}
        onOpenChange={setFollowupOpen}
        meetingId={meetingId}
      />
      <PeopleDialog
        open={peopleOpen}
        onOpenChange={setPeopleOpen}
        onChanged={() => void loadParticipants()}
      />
      <MeetingDetailsDialog
        open={detailsOpen}
        releasePlayers={releasePlayers}
        reload={reloadAfterTrim}
        onOpenChange={setDetailsOpen}
        meeting={meeting}
        progress={jobProgress}
        queue={queuePosition}
        segmentCount={segments.length}
        projectNames={projectNames}
        participants={participants}
        folders={allFolders}
        folderIds={meetingFolderIds}
        onSaved={onMetadataSaved}
        template={{
          chosen: templateInfo.templateName,
          minutesTemplate: templateInfo.minutesTemplate,
          minutesAuto: templateInfo.minutesAuto,
          minutesFile: templateInfo.minutesFile,
          minutesBasis: minutesBasis
            ? documentBasisText(minutesBasis, "minutes", t, i18n.language)
            : null,
          notesBasis: notesBasis
            ? documentBasisText(notesBasis, "enhanced_notes", t, i18n.language)
            : null,
        }}
      />
      <SpeakerNamesDialog
        open={speakersOpen}
        onOpenChange={setSpeakersOpen}
        meetingId={meetingId}
        speakers={speakers}
        segments={segments}
        suggestions={nameHints.list}
        onDismissSuggestion={(s) => void nameHints.dismiss(s)}
        player={player}
        onChanged={onSpeakersChanged}
      />
      <RetranscribeDialog
        open={retranscribeOpen}
        onOpenChange={setRetranscribeOpen}
        meeting={meeting}
        onFinished={loadSegments}
        initial={retranscribeInitial}
      />
      <TrimAudioDialog
        open={trimOpen}
        onOpenChange={setTrimOpen}
        meeting={meeting}
        onWillTrim={releasePlayers}
        onTrimFailed={restorePlayers}
        onTrimmed={onTrimmed}
      />
      <TranslateDialog
        open={translateOpen}
        onOpenChange={setTranslateOpen}
        meetingId={meetingId}
        variants={variants}
        transcriptLanguage={languageInfo?.code ?? null}
        onTranslated={async () => {
          await reloadVariants();
        }}
        onCompare={() => setCenterTab("compare")}
      />
      <Dialog
        open={templateOpen}
        onOpenChange={setTemplateOpen}
        title={t("meetings.actions.templateTitle")}
        description={t("meetings.actions.templateBody")}
        closeLabel={t("meetings.actions.close")}
        footer={
          <Button onClick={() => setTemplateOpen(false)}>
            {t("meetings.actions.close")}
          </Button>
        }
      >
        <div data-testid="template-dialog">
          <MeetingTemplatePicker meetingId={meetingId} menuPortal />
        </div>
      </Dialog>
      <TemplateManagerDialog
        open={managerOpen}
        onOpenChange={setManagerOpen}
        onChanged={() => void reloadTemplate().catch(() => {})}
      />
      {regenerateGuard.dialog}
      <Dialog
        open={regenOpen}
        onOpenChange={setRegenOpen}
        title={t("meetings.actions.regenWithTemplateTitle")}
        description={t("meetings.actions.regenWithTemplateBody")}
        closeLabel={t("meetings.actions.close")}
        footer={
          <>
            <Button variant="secondary" onClick={() => setRegenOpen(false)}>
              {t("meetings.actions.close")}
            </Button>
            <Button
              variant="secondary"
              data-testid="regen-notes-go"
              onClick={() => generateWithChoice("notes")}
            >
              {t("meetings.actions.regenNotes")}
            </Button>
            <Button
              data-testid="regen-minutes-go"
              onClick={() => generateWithChoice("minutes")}
            >
              {t("meetings.actions.regenMinutes")}
            </Button>
          </>
        }
      >
        <div className="space-y-4" data-testid="regen-template-dialog">
          <MeetingTemplatePicker meetingId={meetingId} menuPortal />
          <DocBasisFields
            variants={variants}
            value={regenChoice}
            onChange={setRegenChoice}
          />
        </div>
      </Dialog>
      <FolderPickerDialog
        meeting={moveOpen ? meeting : null}
        folders={allFolders}
        onClose={() => setMoveOpen(false)}
        onSaved={() => {
          void loadFolders();
          notifyMeetingsChanged();
        }}
      />
      <Dialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title={t("meetings.list.deleteConfirmTitle")}
        closeLabel={t("meetings.list.cancel")}
        footer={
          <>
            <Button variant="secondary" onClick={() => setDeleteOpen(false)}>
              {t("meetings.list.cancel")}
            </Button>
            <Button
              variant="danger"
              data-testid="meeting-delete-confirm"
              onClick={() => void confirmDelete()}
            >
              {t("meetings.list.deleteButton")}
            </Button>
          </>
        }
      >
        <p className="text-sm text-text/80">
          {t("meetings.list.deleteConfirm")}
        </p>
      </Dialog>
    </>
  );
};
