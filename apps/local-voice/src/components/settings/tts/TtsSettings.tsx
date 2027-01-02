import {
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
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";
import {
  commands,
  type AutoTagOptions,
  type Book,
  type PageInfo,
  type TtsStatus,
} from "@/bindings";
import { useTextHistory } from "../../../hooks/useTextHistory";
import { HistoryButtons } from "./editor/HistoryButtons";
import { defaultAutoTagOptions } from "./tags/AutoTagDialog";
import { canonicalizeTags, canonicalizeTagsAt } from "@/lib/tags/registry";
import { useTagLanguage } from "./tags/tagLanguage";
import { ScriptWorkshopDialog } from "./books/ScriptWorkshopDialog";
import { audioExportName } from "@/lib/utils/exportName";
import { openModelsArea } from "@/components/settings/models/ModelsSettings";
import { openVoiceManager } from "@/components/settings/models/voices";
import { useFussleisteStore } from "@/stores/fussleisteStore";
import { useSettings } from "../../../hooks/useSettings";
import { ShortcutInput } from "../ShortcutInput";
import {
  FilesSidebar,
  ColumnStrip,
  PagesSidebar,
  TtsHelpDock,
} from "./WorkspaceSidebars";
import { ReaderFolders } from "./ReaderFolders";
import { useReaderFolders } from "./useReaderFolders";
import {
  BookFolderGroups,
  BookFolderHead,
  MissingEdition,
  editionNotes,
  useBookKiDocs,
} from "./BookFolder";
import { editionsOf, readingEdition } from "@/lib/library/editions";
import {
  FOLDER_ALL,
  bookFolderKey,
  projectIdOf,
  type BookFolder as FolderEntry,
} from "@/lib/reader/folders";
import { auspacken, fehlerText } from "@/lib/projekte";
import { meldeProjekte } from "@/lib/projekteBus";
import { ResizeHandle } from "../../ui/ResizeHandle";
import { useWorkspaceLayout } from "./useWorkspaceLayout";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { PageShell } from "../../ui/PageShell";
import { SettingContainer } from "../../ui/SettingContainer";
import { Input } from "../../ui/Input";
import { Button } from "../../ui/Button";
import { Dialog } from "../../ui/Dialog";
import { SpeechConfirmDialog } from "./SpeechConfirmDialog";
import { ToggleSwitch } from "../../ui/ToggleSwitch";
import { Slider } from "../../ui/Slider";
import { Select } from "../../ui/Select";
import { TabList } from "../../ui/TabList";
import {
  TtsChipEditor,
  type ChipEditorFinding,
  type ChipEditorInsertApi,
  type ChipEditorSuggestion,
  type PasteRecordResult,
} from "./editor/TtsChipEditor";
import { ScriptCheckPanel } from "./editor/ScriptCheckPanel";
import { EditorMenu } from "./editor/EditorMenu";
import {
  checkScript,
  isHintFinding,
  replaceFindingEverywhere,
  type ScriptFinding,
} from "@/lib/voices/scriptCheck";
import { useTagProvider } from "./tags/tagProvider";
import {
  providerSpeakerRefs,
  useSpeakerProvider,
  useSpeakers,
} from "./speakers";
import { useEngineCaps } from "./useEngineCaps";
import { SpeakerSwapDialog } from "./speakers/SpeakerSwapDialog";
import { ReplaceSpeakerDialog } from "./speakers/ReplaceSpeakerDialog";
import type { SentenceClock } from "./reader/useSentenceClock";
import { useContextMenu, type ContextMenuItem } from "../../ui/ContextMenu";
import {
  applySwap,
  speakersInText,
  suggestSwap,
  type LangVoice,
} from "@/lib/voices/speakerSwap";
import { voiceColor } from "@/lib/voices/palette";
import { resolveSuggestion } from "./tags/AutoTagBar";
import { ReadAloudActions } from "./ReadAloudActions";
import {
  documentTitle,
  takeLibraryAutoplay,
  takeLibraryKiDoc,
  type LibraryKiDocRequest,
} from "@/lib/library/books";
import { ReaderDrop } from "@/components/library/ReaderDrop";
import {
  getReaderOrigin,
  originCovers,
  publishReaderEnded,
  publishReaderNowPlaying,
  requestLibraryBook,
  setReaderOrigin,
  useReaderOrigin,
} from "@/lib/library/readerOrigin";
import { ReaderLanguage } from "@/components/library/ReaderLanguage";
import { ExportDialog } from "@/components/library/ExportDialog";
import {
  clearResumePoint,
  loadResumePoint,
  saveResumePoint,
} from "../../../lib/reader/resumePoint";
import {
  addBookmark,
  loadBookmarks,
  removeBookmark,
  type Bookmark,
} from "../../../lib/reader/bookmarks";
import {
  bookInfo,
  buildContents,
  chapterAt,
  type ContentsEntry,
} from "../../../lib/reader/contents";
import { usePersistentState } from "../../../hooks/usePersistentState";
import { registerPageHelp } from "../../help/pageHelp";
import { useSectionActive } from "../../shell/KeepAlive";
import { useReadingSession } from "@/lib/library/useReadingSession";
import { useDebouncedValue } from "../../../hooks/useDebouncedValue";
import {
  TTS_TARGET_LANGS,
  targetLangCode,
} from "../../../lib/constants/languages";
import { open, save } from "@tauri-apps/plugin-dialog";
import { Glyph } from "../../ui/AudioPlayer";
import {
  ArrowLeft,
  FolderMinus,
  FolderPlus,
  MessageSquare,
  PanelRightClose,
  Plug,
  Replace,
  Settings,
  Speech,
  TriangleAlert,
} from "lucide-react";
import { VOICE_MANAGE, useVoiceChoice } from "./useVoiceChoice";
import { detectLanguage, isKnownLanguage } from "@/lib/reader/language";
import { SamplePlayButton } from "./providers/SamplePlayButton";
import { VoiceTryButton } from "./providers/VoiceTryButton";
import { sentenceAfterProgress, shownSentenceNumber } from "./sentenceCounter";
import {
  endReaderSession,
  startReaderReading,
  ensureReaderSessionListeners,
  readerSession,
  sentencePieceStarted,
  sessionRef,
  type SentenceStart,
} from "./readerSession";
import { cleanPieces, cleanSpans, retimeClock } from "@/lib/speechTiming";
import {
  ReaderView,
  type ReaderMark,
  type ReaderPageInfo,
  type ReaderViewApi,
} from "./reader/ReaderView";
import { ReaderPlayerBar } from "./reader/ReaderPlayerBar";
import {
  LIVE_LANGS,
  ReaderLiveCaption,
  liveLangName,
} from "./reader/ReaderLiveCaption";
import { useReaderLive } from "./reader/useReaderLive";
import { ReaderVoiceList, groupVoices } from "./reader/ReaderVoiceList";
import { paragraphTarget } from "@/lib/reader/paragraphs";
import { type KorrekturSchluessel } from "@/lib/reader/korrekturAblage";
import {
  erledigeStart,
  merkeStart,
  neueStartKennung,
  offenerStart,
  offenerStartFuer,
  type OffenerStart,
} from "@/lib/reader/offeneStarts";
import { beantrageStart, startFehler } from "@/lib/reader/startAbsicht";
import { uiSitzung } from "@/lib/reader/sitzung";
import {
  KORREKTUR_FRIST_MS,
  appAblage,
  beiGespeichert,
  beiKonflikt,
  leseUebersetzung as leseUebersetzungApp,
} from "@/lib/reader/korrekturAblageApp";
import {
  bearbeitbar,
  fehlerDes,
  leererAutomat,
  markSchluessel,
  teilDes,
  uebergang,
  type Automat,
  type Ereignis,
  type Wahl,
} from "@/lib/reader/feldZustand";
import { ReaderBookmarks } from "./reader/ReaderBookmarks";
import { ReaderContents } from "./reader/ReaderContents";
import { ReaderSearch } from "./reader/ReaderSearch";
import { bookStart, skipHeadingMark } from "../../../lib/reader/bookStart";
import { useKiDocuments } from "./kidocs/useKiDocuments";
import { KiDocumentsPanel } from "./kidocs/KiDocumentsPanel";
import { KiDocumentHeader } from "./kidocs/KiDocumentHeader";
import {
  BOOK_SHEETS_QUERY,
  BookSheets,
  type BookSheet,
} from "./kidocs/BookSheets";
import { inForeignDialog, isTextEntry } from "./booktalk/keys";
import { BookTalkPanel } from "./booktalk/BookTalkPanel";
import type { BookSpot, BookTalkHost } from "./booktalk/useBookVoice";
import {
  HYDRATED_EVENT as PROGRESS_HYDRATED,
  bookFrontier,
  raiseFrontier,
  textProgressKey,
} from "../../../lib/library/progress";
import {
  VOICE_PREFS_EVENT,
  bookVoiceKey,
  clearPref,
  hasBookPref,
  langVoiceKey,
  prefLanguage,
  resolveVoicePref,
  writeDesktopPref,
} from "../../../lib/reader/voicePrefs";
import { KurzbuchPanel } from "./kidocs/KurzbuchPanel";
import { KURZBUCH_TEMPLATE_ID, parseKurzbuch } from "@/lib/kurzbuch/kurzbuch";
import { KiDocumentDialog, type KiSelection } from "./kidocs/KiDocumentDialog";
import { kiErrorText, type KiFilter } from "./kidocs/kiDocs";
import { useBookTerms, type TermMark } from "./terms/useBookTerms";
import { TermsMenu } from "./terms/TermsMenu";
import { TermDialog } from "./terms/TermDialog";
import {
  searchUrl,
  spokenExplanation,
  type SearchPreset,
} from "./terms/termSearch";
import { openUrl } from "@tauri-apps/plugin-opener";
import { IsbnDialog } from "./reader/IsbnDialog";
import { applyBookTitle, findIsbn } from "@/lib/reader/isbn";
import {
  markUnverifiable,
  parsePasteLog,
  verifyPasteLog,
  type PasteLogEntry,
} from "@/lib/reader/pasteLog";
import type { IsbnBook, LibraryBook, TranslateJob } from "@/bindings";
import { bindPageStateLive, getPageStateStore } from "@/lib/reader/pageStore";
import { PageSaveError } from "@/lib/reader/pageState";
import {
  READER_FONTS,
  READER_THEMES,
  ReaderToolbar,
} from "./reader/ReaderToolbar";
import type { ReaderFont, ReaderTheme } from "./reader/ReaderToolbar";
import { InfoPopover } from "./reader/InfoPopover";
import { useKeepAwake } from "./reader/useKeepAwake";
import { parseReaderDoc } from "@/lib/reader/readerDoc";
import { stripPageMarks, toSpokenScript } from "@/lib/reader/spokenScript";
import {
  prepareText,
  type PrepResult,
  type PrepStep,
} from "@/lib/reader/textPrep";
import { TextPrepDialog } from "./TextPrepDialog";
import { AusspracheDialog } from "./AusspracheDialog";
import { wortAusMarkierung } from "@/lib/reader/lexikon";
import {
  addChunk,
  emptyStream,
  streamText,
  warningText,
  type TransformProgress,
  type TranslateChunk,
  type TranslateStreamState,
} from "@/lib/reader/translationStream";
import {
  SentenceLocator,
  type SourceRange,
} from "@/lib/reader/sentenceLocator";

/// Abspieltempo der Transportleiste. Bewusst grob gestuft: feiner regelt der
/// Schieber in den Einstellungen, hier will man im Hoeren einmal schneller
/// oder langsamer stellen, nicht justieren.
/// Tempostufen der Transportleiste. 0,5x ist dabei, seit der feinstufige
/// Regler aus den Einstellungen entfallen ist: dieselbe Einstellung an zwei
/// Orten war eine Dublette, aber der langsamste Wert soll bleiben.
const SPEEDS = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
/** Von der Bibliothek gesetzte Vorlesen-Seite (`openInReader`). */
const storedActivePage = (): string | null => {
  try {
    return window.localStorage.getItem("lva.ui.tts.activePage");
  } catch {
    return null;
  }
};

/** Obergrenze für das Warten auf den Aussprache-Kontext im Kern (lva#992). */
const LEXIKON_ZEITLIMIT_MS = 3000;
type LexikonKontextWahl = { buch_id: string | null; seite_id: string | null };
/** Geladener Stand einer Seite: Seite und fortlaufende Ladenummer (lva#1249). */
type Ladestand = { seite: string | null; nr: number };
/** Pro Seitenladung eine Sitzung vom weiterlaufenden Kern (lva#1122). */
let lexikonSitzung: Promise<number> | undefined;
const ladeLexikonSitzung = () => {
  lexikonSitzung ??= commands
    .lexikonSitzung()
    .then((r) => {
      if (r.status !== "ok") throw new Error(r.error);
      return r.data;
    })
    .catch((e: unknown) => {
      lexikonSitzung = undefined;
      throw e;
    });
  return lexikonSitzung;
};
let lexikonEpoche = 0;
const naechsteLexikonEpoche = () => ++lexikonEpoche;

const speedLabel = (value: number) =>
  `${value.toFixed(2).replace(".", ",")}\u00d7`;

/// Erlaubte MP3-Bitraten (kbit/s) — dieselben vier Stufen wie in
/// `settings.rs`; mehr Stufen muesste die Oberflaeche auch erklaeren.
const EXPORT_BITRATES = [128, 192, 256, 320];

/// Glaettung der Restzeit-Schaetzung: der neu gemessene Wert geht mit 30 %
/// ein. Die ersten Saetze sind langsamer (das Modell laedt noch), eine rohe
/// Hochrechnung springt deshalb von Satz zu Satz wild.
const ETA_SMOOTHING = 0.3;
/** Buchteile (lva#150): so viele Sätze vor dem Ende beginnt der Anlauf des
 *  nächsten Teils — so viele, wie der Vorpuffer vorausrechnet. */
const PART_LEAD_SENTENCES = 3;

/// Restdauer als "2:30", ab einer Stunde als "1:05:00". Auf 5 Sekunden
/// gerundet: sekundengenau zappelt die Zahl bei jedem Satz, ohne mehr zu
/// sagen als die gerundete.
const formatEta = (seconds: number) => {
  const total = Math.max(5, Math.round(seconds / 5) * 5);
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const secs = String(total % 60).padStart(2, "0");
  if (hours > 0) {
    return `${hours}:${String(minutes).padStart(2, "0")}:${secs}`;
  }
  return `${minutes}:${secs}`;
};

/** Fehlercode des Backends, wenn der Nutzer abgebrochen hat. */
const TRANSFORM_CANCELLED = "transform_cancelled";

/** Stand, auf dem die offene Startabsicht dieser Kennung aufbaut. */
const erwartetFuer = (jobId: string | null): number | null =>
  jobId ? (offenerStart(jobId)?.erwartet ?? null) : null;

/** Absender eines Kern-Ereignisses: Auftragsnummer und angeschlossene Starts. */
type Absender = { auftrag?: string; tickets?: string[] };

/** Gehört das Ereignis zu diesem Auftrag (lva#1256)? Gleicher Text und gleiche
 *  Sprache genügen nicht. */
const vonAuftrag = (
  a: { jobId: string | null; kern: string | null },
  p: Absender | null | undefined,
) =>
  !!p &&
  ((a.jobId !== null && !!p.tickets?.includes(a.jobId)) ||
    (a.kern !== null && p.auftrag === a.kern));

/** Hintergrund-Übersetzung des Backends, nur wenn sie zu diesem Text und dieser Sprache gehört. */
const fetchTranslateJob = async (
  text: string,
  lang: string,
  jobId: string | null,
  seite: string | null,
): Promise<TranslateJob | null> => {
  try {
    return (
      (await commands.ttsTranslateJob(
        text,
        lang,
        jobId,
        seite,
        erwartetFuer(jobId),
      )) ?? null
    );
  } catch {
    return null;
  }
};

/** Verlauf der Uebersetzung: je Seite UND Sprache (Englisch und Franzoesisch
 *  haben jeweils ihre eigenen Schritte). */
/** Verlauf der Übersetzung je Seite, Original und Sprache (lva#1249): Schritte zu
 *  einem anderen Original dürfen nie unter dem neuen gespeichert werden. */
const translationHistoryKey = (
  page: string | null | undefined,
  original: string,
  lang: string,
) => {
  // Das Original selbst, kein Prüfwert: „Af“ und „FA“ trafen denselben Wert.
  return `${page ?? "-"}\u0000translation\u0000${lang}\u0000${original.trim()}`;
};

/** Wache über den laufenden Auftrag (lva#1256): Abstand der Abfragen (nach
 *  Fehlschlägen wachsend bis zum Höchstabstand), Frist je Abfrage, und wie oft in
 *  Folge der Kern keinen laufenden Auftrag bestätigen muss, ehe der Abschluss
 *  ohne Rückgabe des Aufrufs läuft. */
const WACHE_ABSTAND_MS = 2000;
const WACHE_ABSTAND_MAX_MS = 30000;
const WACHE_ABFRAGE_FRIST_MS = 10000;
const WACHE_BEENDET_MAX = 3;
/** Kurz nach dem Start wird die Auftragskennung erfragt (Abbruch, lva#1256). */
const KENNUNG_NACH_MS = 300;
/** Der Kern hat nichts abgebrochen: der genannte Auftrag läuft nicht mehr. */
const JOB_MISMATCH = "job_mismatch";

/** Läuft eine Anfrage nicht in `ms` ab, gilt sie als gescheitert (lva#1249). */
const mitFrist = <T,>(p: Promise<T>, ms: number): Promise<T> =>
  new Promise<T>((resolve, reject) => {
    const zeit = setTimeout(() => reject(new Error("Zeitüberschreitung")), ms);
    p.then(
      (v) => {
        clearTimeout(zeit);
        resolve(v);
      },
      (e) => {
        clearTimeout(zeit);
        reject(e);
      },
    );
  });

// Die Sitzung überdauert das Aushängen der Seite (readerSession.ts).
const SESSION_TAB = sessionRef("tab");
const SESSION_DOC_ID = sessionRef("docId");
const SESSION_RESUME_KEY = sessionRef("resumeKey");
const SESSION_LAST_PAGE = sessionRef("lastPage");

export const TtsSettings = () => {
  const { t, i18n } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const uiLang = i18n.language?.split("-")[0] ?? "en";
  const tagLang = useTagLanguage();
  /** Tag- und Sprecher-Chips in allen drei Text-Reitern. Reihenfolge zählt
   *  nur bei gleichem Startoffset — Tags (`[…]`) und Sprecher (`<…>`,
   *  `Name:`) können sich nicht überschneiden. */
  const tagProvider = useTagProvider();
  const speakerProvider = useSpeakerProvider();
  const chipProviders = useMemo(
    () => [tagProvider, speakerProvider],
    [tagProvider, speakerProvider],
  );
  /** Bekannte Sprecher fuer die Skript-Pruefung -- dieselbe Liste, gegen die
   *  auch die Sprecher-Chips abgeglichen werden: bei Fish die aufgenommenen
   *  Stimmen, bei einem Anbieter mit Stimmwechsel (Phonon u. a.) seine Stimmen. */
  const speakers = useSpeakers();
  /** Ansicht beim Öffnen eines Texts wählen (gesetzt weiter unten, wo die Wahl lebt). */
  const openModeRef = useRef<((loaded: string) => void) | null>(null);
  /** Was die gewaehlte Engine kann (Sprecher im Skript, Stil-Tags): die Seite
   *  richtet sich nach den Faehigkeiten, nicht nach dem Namen der Engine. */
  const engineCaps = useEngineCaps();
  /** Ein Anbieter ohne Stil-Tags (Phonon): nur Pausen anbieten und erklaeren. Fish und
   *  Piper behalten ihre bisherige Darstellung. */
  const pausesOnly = engineCaps.kind === "provider" && !engineCaps.styleTags;
  /** Skript-Pruefung: Bestaetigungsdialog vor Vorlesen/Speichern, wenn es
   *  Befunde gibt. Traegt, was nach "Trotzdem" laufen soll. */
  const [checkDialog, setCheckDialog] = useState<"speak" | "save" | null>(null);
  /** Einfüge-API des Editors im AKTIVEN Reiter (es ist immer nur einer
   *  gemountet) — Ziel für Palette-Klick und Palette-Drag. */
  const editorApiRef = useRef<ChipEditorInsertApi | null>(null);
  const [status, setStatus] = useState<TtsStatus | null>(null);
  // The text you were about to have read out survives leaving the page —
  // losing a pasted article because you glanced at the model list is the
  // kind of loss nobody forgives.
  // Der Arbeitsstand gehoert der SEITE, nicht mehr der App: Text,
  // Zusammenfassung, Quelle und offener Reiter werden je Seite geladen und
  // gespeichert (state.json im Seitenordner). Die localStorage-Werte von
  // frueher werden einmalig in die erste Seite uebernommen.
  const [text, setText] = useState<string>("");
  // Auto-Tagging-Einstellungen der Seite (state.json); ohne eigene die
  // zuletzt benutzten aus den Einstellungen, sonst die Voreinstellung.
  const [autoTagOptions, setAutoTagOptions] = useState<AutoTagOptions | null>(
    null,
  );
  /** T4 Auto-Tagging: offene Vorschläge im Original-Reiter (gestrichelte
   *  Chips im Editor). Gehört der Seite hier, weil sowohl der Editor
   *  (Popover-Buttons) als auch AutoTagBar ("Alle annehmen/verwerfen")
   *  dieselbe Liste + denselben Text splicen müssen. */
  const [tagSuggestions, setTagSuggestions] = useState<ChipEditorSuggestion[]>(
    [],
  );
  /** Text, gegen den `tagSuggestions`-Offsets aktuell gültig sind (Review-
   *  Befund 2: Race zwischen Erzeugung/Anzeige eines Vorschlags und seiner
   *  Anwendung). `null` ohne offene Liste. Wird bei JEDER erfolgreichen
   *  Text-Änderung (Einzel- oder Alle-annehmen) auf den neuen Text
   *  nachgezogen — weicht der tatsächliche `text` trotzdem davon ab, hat der
   *  Nutzer zwischendurch getippt, und Annehmen verwirft statt zu splicen. */
  const [tagSuggestionsSourceText, setTagSuggestionsSourceText] = useState<
    string | null
  >(null);
  const [pages, setPages] = useState<PageInfo[]>([]);
  /** Immer die Seitenliste des letzten Renders (Hinweise aus Rückrufen nennen die Seite). */
  const pagesRef = useRef<PageInfo[]>([]);
  pagesRef.current = pages;
  const [activePage, setActivePage] = usePersistentState<string>(
    "tts.activePage",
    "",
  );
  // lva#1011: Buch aus der Bibliothek. Wechselt die Seite aus dem Buch heraus,
  // gilt der Leser wieder als Vorlesen (nur auf Seitenwechsel reagieren, nicht
  // auf das Setzen des Buchs, das kurz vor dem neuen activePage kommt).
  const readerOrigin = useReaderOrigin();
  useEffect(() => {
    const origin = getReaderOrigin();
    if (origin && activePage && !originCovers(origin, activePage))
      setReaderOrigin(null);
  }, [activePage]);
  // Vorlesen bleibt beim Bereichswechsel erhalten (KeepAlive, Patrick 03.11.).
  // Öffnet die Bibliothek ein anderes Buch, steht es nur im Speicher: beim
  // Sichtbarwerden übernehmen.
  const sectionActive = useSectionActive();
  const sectionActiveRef = useRef(sectionActive);
  sectionActiveRef.current = sectionActive;
  useEffect(() => {
    if (!sectionActive) return;
    const stored = storedActivePage();
    if (stored && stored !== activePage) setActivePage(stored);
    // Nur beim Sichtbarwerden.
  }, [sectionActive]);
  // Beide Seitenspalten starten offen. Eingeklappt zeigten sie nur ein
  // 18-Pixel-Symbol, und wer sie nie aufklappte, hielt sie fuer Reiter ohne
  // Funktion — obwohl darin die Arbeitsblaetter und die erzeugten Aufnahmen
  // liegen. Wer sie zuklappt, behaelt das (persistent).
  // ".v3"-Schluessel: die vorherigen Schluessel haben bei Bestandsnutzern den
  // alten Wert persistiert — ohne Umbenennung saehe niemand den neuen Default.
  const [pagesCollapsed, setPagesCollapsed] = usePersistentState<string>(
    "tts.pagesCollapsed.v3",
    "0",
  );
  const [filesCollapsed, setFilesCollapsed] = usePersistentState<string>(
    "tts.filesCollapsed.v3",
    "0",
  );
  // Rechte Leiste: Dateien oder Hilfe. Die Hilfe ist ein Reiter derselben
  // Leiste, kein Fenster — sie soll neben dem Text stehen, nicht davor.
  // Erster Start: Hilfe, damit niemand die Leiste fuer eine leere
  // Dateiliste haelt. Ein gespeicherter Reiter hat immer Vorrang.
  const [helpOpenValue, setHelpOpenValue] = usePersistentState<string>(
    "tts.helpOpen",
    "0",
  );
  const helpOpen = helpOpenValue === "1";
  // Das Hilfe-Menü der Titelleiste schaltet dieselbe Hilfe.
  useEffect(
    () =>
      sectionActive
        ? registerPageHelp(() =>
            setHelpOpenValue(helpOpenValue === "1" ? "0" : "1"),
          )
        : undefined,
    [helpOpenValue, setHelpOpenValue, sectionActive],
  );
  // Anordnung rechts vom Editor (gestapelt oder nebeneinander) und die
  // per Ziehgriff verstellbaren Breiten; alles bleibt ueber Neustarts.
  // Rechte Spalte ganz ausblenden (Variante A, Codex 01.11.).
  const [rightHiddenStored, setRightHidden] = usePersistentState<"1" | "0">(
    "tts.rightHidden",
    "0",
  );
  const rightHidden = rightHiddenStored === "1";
  const ws = useWorkspaceLayout(
    pagesCollapsed === "1",
    filesCollapsed === "1",
    rightHidden,
  );
  /** Erst nach dem Laden einer Seite darf gespeichert werden — sonst
   *  ueberschriebe der leere Anfangszustand den echten. */
  const pageLoaded = useRef(false);
  /** Die Seite, deren Stand angezeigt wird (lva#1250). Solange sie nicht die
   *  aktive Seite ist (lädt noch oder Laden gescheitert), ist der Editor gesperrt. */
  const [geladeneSeite, setGeladeneSeite] = useState<string | null>(null);
  /** Seite, deren Stand nicht gelesen werden konnte; sie wird nicht gespeichert. */
  const [ladeFehler, setLadeFehler] = useState<string | null>(null);
  /** „Erneut laden“ zählt hoch und startet das Laden neu. */
  const [ladeVersuch, setLadeVersuch] = useState(0);
  const seiteGesperrt = !!activePage && geladeneSeite !== activePage;
  const seiteGesperrtRef = useRef(seiteGesperrt);
  seiteGesperrtRef.current = seiteGesperrt;
  /** Die zuletzt erfolgreich geladene Seite; ihr gehört der angezeigte Zustand,
   *  auch noch während eine andere lädt (Sichern beim Wechsel). */
  const geladenRef = useRef<string | null>(null);
  /** Bereich von Editor und Leseansicht; gesperrt `inert` (React 18 kennt das
   *  Attribut nicht, daher per Ref). */
  const seitenInhaltRef = (el: HTMLDivElement | null) => {
    if (el) el.inert = seiteGesperrt;
  };
  /** „Lädt …“ erst nach kurzer Zeit zeigen, damit schnelles Laden nicht flackert. */
  const [ladeHinweis, setLadeHinweis] = useState(false);
  useEffect(() => {
    setLadeHinweis(false);
    if (!seiteGesperrt || ladeFehler === activePage) return;
    const timer = window.setTimeout(() => setLadeHinweis(true), 300);
    return () => window.clearTimeout(timer);
  }, [seiteGesperrt, ladeFehler, activePage]);
  // Die Seite, deren Text gerade im Feld steht (lva#1242). Sie wechselt erst,
  // wenn der Text der neuen Seite geladen ist. Ergebnisse und Rückgängig, die
  // für eine andere Seite begonnen wurden, setzen nichts mehr: bei gleichem
  // Text landete sonst Text der alten Seite per Autosave auf der neuen.
  const textSeite = useRef<string | null>(null);
  /** Fortlaufende Nummer jedes gelungenen Ladens (lva#1249). Ein Auftrag merkt sie
   *  sich beim Start; nur bei gleicher Nummer darf sein Ergebnis übernommen,
   *  gespeichert oder rückgängig gemacht werden. Das trennt auch A, B, A. */
  const ladeNr = useRef(0);
  const ladestand = (): Ladestand => ({
    seite: textSeite.current,
    nr: ladeNr.current,
  });
  /** Gilt der beim Start gemerkte Stand noch? */
  const giltNoch = (stand: Ladestand) =>
    pageLoaded.current &&
    stand.seite !== null &&
    ladeNr.current === stand.nr &&
    textSeite.current === stand.seite &&
    // Lädt schon eine andere Seite, gilt der alte Stand nicht mehr (lva#1250).
    activePageRef.current === stand.seite;
  /** Rückgängig nur auf dem geladenen Stand, auf dem die Änderung geschah, und
   *  nur, solange der Text noch das Ergebnis der Änderung ist. */
  const rueckgaengig = (previousText: string, nachText: string) => {
    const stand = ladestand();
    return () => {
      if (giltNoch(stand) && textRef.current === nachText)
        setText(previousText);
      else toast(t("tts.pageChangedMeanwhile"));
    };
  };
  /** Übernahme für das Editor-Menü (lva#1250): Stand und Reiter beim Start
   *  merken; gesetzt wird nur, wenn beide noch gelten und der Text unverändert
   *  ist. Prüft hier, nicht im Menü: das kann inzwischen ausgehängt sein. */
  const editorAuftrag = () => {
    const stand = ladestand();
    const reiter = tabRef.current;
    // Übersetzung: nur in der Freigabe, in der der Auftrag begann (lva#1256).
    const gen =
      reiter === "translation" ? automatRef.current.gen : undefined;
    return (next: string, erwartet: string) => {
      const jetzt =
        reiter === "original"
          ? textRef.current
          : reiter === "translation"
            ? translationRef.current
            : summaryRef.current;
      if (
        !giltNoch(stand) ||
        tabRef.current !== reiter ||
        jetzt !== erwartet ||
        (reiter === "translation" && automatRef.current.auftrag)
      ) {
        toast(t("tts.pageChangedMeanwhile"));
        return false;
      }
      if (reiter === "original") setText(next);
      else if (reiter === "translation") {
        if (!korrigiere(next, gen)) {
          toast(t("tts.pageChangedMeanwhile"));
          return false;
        }
      } else setSummary(next);
      return true;
    };
  };
  /** Zählt fertig geladene Seiten (Buchteile: Weiterlesen nach dem Laden). */
  const [pageLoadTick, setPageLoadTick] = useState(0);
  /** Zählt Rettungsstände, die beim Laden noch nicht in der Datei standen:
   *  erzwingt den Lade-Autosave, der sie schreibt. */
  const [rescueTick, setRescueTick] = useState(0);
  /** Zu welchem Reiter die laufende Sprechsitzung gehoert. Fortsetzen und
   *  Satzspruenge gelten nur fuer sie — ein anderer Reiter startet neu. */
  const sessionTab = SESSION_TAB;
  /** Zielsprache der Uebersetzung — dieselbe Einstellung wie in der
   *  Audio-Uebersetzung, damit man sie nicht an zwei Stellen pflegt. */
  const targetLang = getSetting("tts_translate_lang") ?? "English";
  /** Dialog: die aktuelle Seed-Stimme unter einem Namen sichern. */
  /** Text des offenen KI-Dokuments — dritter Reiter (lva#183). */
  const [summary, setSummary] = useState<string>("");
  /** Offenes KI-Dokument der Seite; null zeigt die Liste. */
  const [openDocId, setOpenDocId] = useState<string | null>(null);
  const openDocIdRef = useRef(openDocId);
  openDocIdRef.current = openDocId;
  /** Zu welcher Seite und welchem Dokument `summary` gehört. Seite und
   *  Dokument stehen zusammen, damit nie ein Text unter einer fremden Seite
   *  gesichert wird. */
  const [docLoaded, setDocLoaded] = useState<{
    page: string;
    id: string;
  } | null>(null);
  const docLoadedFor =
    docLoaded && docLoaded.page === activePage ? docLoaded.id : null;
  /** Zuletzt gesicherter Text des offenen Dokuments. */
  const docSaved = useRef<string>("");
  /** Noch nicht gesicherte Änderung (gebündelt, siehe saveOpenDoc). */
  const pendingDocSave = useRef<{
    page: string;
    id: string;
    value: string;
  } | null>(null);
  /** Zusammenfassung aus der Zeit vor den KI-Dokumenten, noch zu übernehmen –
   *  mit ihrer Seite, damit sie nie bei einer anderen Seite landet. */
  const [legacySummary, setLegacySummary] = useState<{
    page: string;
    text: string;
  } | null>(null);
  const [kiFilter, setKiFilter] = usePersistentState<KiFilter>(
    "tts.kidocs.filter",
    "all",
  );
  const [kiDialogOpen, setKiDialogOpen] = useState(false);
  const [kiSelection, setKiSelection] = useState<KiSelection | null>(null);
  /** Nach dem Laden dieses Dokuments sofort vorlesen. */
  const docAutoplay = useRef<string | null>(null);
  /** Dokument der laufenden Sprechsitzung (Abzeichen „Wird vorgelesen“). */
  const sessionDocId = SESSION_DOC_ID;
  const kiDocs = useKiDocuments(activePage || null);
  const [tidying, setTidying] = useState(false);
  const [speeching, setSpeeching] = useState(false);
  const [speechConfirmOpen, setSpeechConfirmOpen] = useState(false);
  const [sourceUrl, setSourceUrl] = useState<string>("");
  const [loadingSource, setLoadingSource] = useState(false);
  const [urlDialogOpen, setUrlDialogOpen] = useState(false);
  const [workshopOpen, setWorkshopOpen] = useState(false);
  /** lva#236: Exportieren (Buch der Seite oder die Seite allein). */
  const [exportBook, setExportBook] = useState<LibraryBook | null>(null);
  const openExport = async () => {
    const page = activePage;
    if (!page) return;
    // Gebündeltes Sichern abwarten nicht nötig: jetzt sichern, damit der
    // Export den Stand von eben sieht (Text, Übersetzungen).
    if (pageLoaded.current) {
      try {
        await savePageState(page, pageStateJson());
      } catch {
        // Ohne gesicherten Stand sähe der Export einen alten Text.
        toast.error(t("tts.pageSaveFailed"));
        return;
      }
    }
    const list = await commands.libraryList().catch(() => null);
    const books = list && list.status === "ok" ? list.data : [];
    const book = books.find((b) => b.text?.page_id === page);
    setExportBook(
      book ?? {
        id: "",
        title: pages.find((p) => p.id === page)?.title ?? t("tts.title"),
        subtitle: null,
        authors: [],
        language: null,
        isbn: null,
        publisher: null,
        publish_date: null,
        pages: null,
        description: null,
        metadata_source: null,
        cover_source: "generated",
        text: { page_id: page, origin: "document", source_name: null },
        audio: null,
        added_ms: 0,
        finished: false,
        // Sprachfassungen (lva#344): leer = Schema 1, der Kern migriert.
        schema: 0,
        editions: [],
        edition_tombstones: [],
        alignments: [],
        aussprache_lexikon: [],
        cover_path: null,
        audio_path: null,
      },
    );
  };
  /** Welcher Reiter offen ist. Das Original bleibt immer erhalten. */
  const [tab, setTab] = useState<"original" | "translation" | "summary">(
    "original",
  );
  const sitzungBindungRef = useRef<{
    tab: string;
    stand: Ladestand;
    original: string;
    lang: string;
    gen: number;
    text: string;
  } | null>(null);
  const bindungGiltRef = useRef(
    (_b: typeof sitzungBindungRef.current): boolean => false,
  );
  /** Gehört die laufende Sprechsitzung zum angezeigten Text? Bei den
   *  KI-Dokumenten zählt neben dem Reiter auch das Dokument (lva#183). */
  const sessionHere = () =>
    sessionTab.current === tab &&
    (tab !== "summary" || sessionDocId.current === openDocIdRef.current) &&
    // Übersetzung: nur dieselbe Seite, dasselbe Original, dieselbe Sprache und
    // Freigabe mit unverändertem Text (lva#1256). Sonst startet Play neu.
    (tab !== "translation" || bindungGiltRef.current(sitzungBindungRef.current));
  // Stimme je Seite UND Reiter, gespeichert mit der Seite (state.json): das
  // Original liest Thorsten, die Uebersetzung Lessac -- und jede Seite behaelt
  // ihre eigene Wahl. Wer die Seite wechselt, bekommt deren Stimme (Patrick
  // 28.10.2026). Werte wie im Dropdown: "@default", "<fish-id>", "piper:<id>",
  // "provider:<id>:<stimme>". Fehlt ein Eintrag, bleibt die aktuelle Stimme.
  const [tabVoices, setTabVoices] = useState<Record<string, string>>({});
  const tabVoicesRef = useRef(tabVoices);
  tabVoicesRef.current = tabVoices;
  /** Reiter, deren Stimme von Hand gewählt wurde: dort stellt die
      Buchsprache nichts mehr um. */
  const [voicesChosen, setVoicesChosen] = useState<Record<string, true>>({});
  /** Sprache des Originaltexts, im Arbeitsstand der Seite gespeichert. */
  const [pageLang, setPageLang] = useState<string | null>(null);
  /** Zielsprache der Live-Übersetzung (`en`), `null`: aus (lva#782). */
  const [liveLang, setLiveLang] = useState<string | null>(null);
  useEffect(() => setLiveLang(null), [activePage]);
  /** Seite, für die die Erkennung gelaufen ist: erst dann stellt die
      Buchsprache Stimmen um. */
  const [langCheckedFor, setLangCheckedFor] = useState<string | null>(null);
  /** "Sprecher auf allen Seiten ersetzen": offen, mit optionaler Vorbelegung. */
  const [replaceSpeaker, setReplaceSpeaker] = useState<{
    from?: string;
  } | null>(null);
  const voiceMenu = useContextMenu(t("tts.voices.title"));
  const [translation, setTranslation] = useState<string | null>(null);
  /** Sprachen, in die diese Seite uebersetzt ist (Reiter ueber dem Feld). */
  const [translatedLangs, setTranslatedLangs] = useState<string[]>([]);
  const addTranslatedLang = (lang: string) =>
    setTranslatedLangs((cur) => (cur.includes(lang) ? cur : [...cur, lang]));
  /** Gezeigte Rohfassungen eingefügter Texte der offenen Seite. NUR Anzeige,
   *  aus dem gesicherten Protokoll des Stores abgeleitet und nie Quelle für ein
   *  Schreiben (state.json `einfuegungen`, älteste zuerst). */
  const [pasteLog, setPasteLogState] = useState<PasteLogEntry[]>([]);
  const shownLogRef = useRef<PasteLogEntry[]>([]);
  /** Zähler: jede Erhöhung öffnet den Dialog „Letzte Einfügungen“ (Hinweis „voll“). */
  const [pasteLogRequest, setPasteLogRequest] = useState(0);
  const [aufbereitenAnfrage, setAufbereitenAnfrage] = useState(false);
  const aufbereitenErledigt = useCallback(() => setAufbereitenAnfrage(false), []);
  /** Die Prüfsummen des gezeigten Protokolls sind noch nicht gegen die
   *  Rohfassungen gehalten: Wiederherstellen und Kopieren bleiben gesperrt. */
  const [pasteChecking, setPasteChecking] = useState(false);
  const publishLog = (next: PasteLogEntry[]) => {
    shownLogRef.current = next;
    setPasteLogState(next);
    setPasteChecking(next.some((e) => e.roh !== undefined));
    // Prüfsummen gegen die Rohfassung: Beschädigtes wird nur angezeigt, nicht gespeichert.
    // Ein überholtes Ergebnis (neuer Stand, andere Seite) setzt nichts.
    // Scheitert die Prüfung, bleibt sie nicht hängen: die Einträge gelten dann
    // als nicht prüfbar (Wiederherstellen gesperrt, Grund im Dialog).
    void verifyPasteLog(next)
      .catch(() => markUnverifiable(next))
      .then((checked) => {
        if (shownLogRef.current !== next) return;
        setPasteLogState(checked);
        setPasteChecking(false);
      });
  };
  // lva#236: eine Übersetzung aus der Bibliothek ist fertig. Ohne das
  // überschriebe ein offenes Vorlesen die Sprachliste beim nächsten Speichern.
  const activePageForEvents = useRef<string>("");
  activePageForEvents.current = activePage ?? "";
  /** Der eine Schreibpfad für state.json (siehe lib/reader/pageState.ts): das
   *  Programm hat genau einen Store, auch Bibliothek, Fassungen und „Sprecher
   *  ersetzen“ schreiben darüber. Hier hängt sich die offene Seite ein. */
  const store = getPageStateStore();
  /** Aktuelle Übersetzungsfunktion für die einmal angehängte Rettungsmeldung. */
  const tRef = useRef(t);
  tRef.current = t;
  useLayoutEffect(
    () =>
      bindPageStateLive(
        {
          isLive: (page) =>
            activePageForEvents.current === page && pageLoaded.current,
          build: () => pageStateJsonRef.current(),
        },
        (page, entries) => {
          if (activePageForEvents.current === page) publishLog(entries);
        },
        // Ein älterer, nicht gespeicherter Stand wurde verdrängt: als Fassung
        // gesichert oder nur im Speicher gehalten. Der Nutzer erfährt es.
        (page, kind) => {
          const tr = tRef.current;
          const title =
            pagesRef.current.find((p) => p.id === page)?.title ?? page;
          // Eine gelungene Kopie ersetzt keine Warnung über weiter nur im
          // Speicher gehaltene Texte derselben Seite: Status nach dem Bestand.
          if (kind === "copy" && store.held(page).length === 0)
            toast.info(
              tr("tts.pageRescuedCopy", {
                title,
                copy: tr("tts.pageUnsavedCopyTitle"),
              }),
              { id: `page-rescued:${page}`, duration: 15000 },
            );
          else
            toast.error(tr("tts.pageRescuedHeld", { title }), {
              id: `page-rescued:${page}`,
              duration: 20000,
            });
        },
      ),
    [],
  );
  useEffect(() => {
    const on = (e: Event) => {
      const d = (e as CustomEvent<{ page: string; lang: string }>).detail;
      if (d && d.page === activePageForEvents.current) addTranslatedLang(d.lang);
    };
    window.addEventListener("lv-page-translated", on);
    return () => window.removeEventListener("lv-page-translated", on);
  }, []);
  /** Zu welchem Text/welcher Sprache `translation` gehoert, und was davon schon im Speicher liegt. */
  const translationFor = useRef("");
  const savedTranslation = useRef<string | null>(null);
  const translationKey = (t: string, lang: string) => `${t}\u0000${lang}`;
  /** Seite, zu der der Feldinhalt gehört (lva#1249). Zusammen mit
   *  `translationFor` (Original + Sprache) ist das der Schlüssel des Feldes;
   *  gesetzt wird beides nur über `feldFuer`, zugleich mit dem Text. */
  const feldSeite = useRef<string | null>(null);
  // Neu zeichnen, auch wenn der Text gleich bleibt (Sperre unten).
  const [, setFeldStand] = useState(0);
  const feldFuer = (key: string) => {
    translationFor.current = key;
    feldSeite.current = textSeite.current;
    setFeldStand((n) => n + 1);
  };
  const feldSchluesselRef = useRef<() => KorrekturSchluessel | null>(() => null);
  /** Schlüssel des Feldinhalts, oder null, wenn er keiner Seite gehört. */
  const feldSchluessel = (): KorrekturSchluessel | null => {
    const seite = feldSeite.current;
    const key = translationFor.current;
    const trenner = key.lastIndexOf("\u0000");
    if (!seite || trenner < 0) return null;
    return { seite, text: key.slice(0, trenner), lang: key.slice(trenner + 1) };
  };
  feldSchluesselRef.current = feldSchluessel;
  /**
   * Zustand des Übersetzungsfelds (lva#1256): ein Automat (`feldZustand.ts`), an
   * dem Bearbeiten, Verlauf, Vorlesen, Fortsetzen und Audioexport hängen.
   * „Bereit“ entsteht nur durch eine gelungene Abfrage für genau diesen
   * Ladestand, dieses Original und diese Sprache, zusammen mit dem Text (ein
   * Render). `gen` zählt jede Sperre und Freigabe: Rückrufe, Dialoge und der
   * Verlauf merken sie sich und ändern nur dieselbe Generation.
   */
  const [automat, setAutomat] = useState<Automat>(leererAutomat);
  const automatRef = useRef(automat);
  /** Ereignis anwenden; die Ref gilt sofort, auch für Rückrufe nach `await`. */
  const melde = (ereignis: Ereignis) => {
    const neu = uebergang(automatRef.current, ereignis);
    if (neu !== automatRef.current) {
      automatRef.current = neu;
      setAutomat(neu);
    }
    return neu;
  };
  const meldeRef = useRef(melde);
  meldeRef.current = melde;
  /** Zählt Abfragen der Übersetzung; ein Start entwertet alle laufenden. */
  const leseNr = useRef(0);
  /** Die aktuelle Wahl (geladene Seite, Original, Sprache), sonst null. */
  const wahlJetzt = (): Wahl | null => {
    const stand = ladestand();
    return stand.seite !== null && giltNoch(stand)
      ? {
          seite: stand.seite,
          nr: stand.nr,
          original: textRef.current,
          lang: targetLangRef.current,
        }
      : null;
  };
  /** Freigabe zum Zeitpunkt des Aufrufs (für Rückrufe nach `await`). */
  const feldBereitJetzt = (gen?: number) =>
    bearbeitbar(automatRef.current, wahlJetzt()) &&
    (gen === undefined || automatRef.current.gen === gen);
  /** Gelesene Fassung anwenden und „bereit“ melden, in einem Render; der
   *  Verlauf übernimmt den Text vorher als Grundstand, damit Rückgängig nie
   *  einen Zwischenstand zurückholt. Nur die Lesung, deren Marke noch gilt. */
  const gibFeldFrei = (
    marke: number,
    stand: Ladestand,
    original: string,
    lang: string,
    wert: string | null,
  ) => {
    if (!stand.seite || marke !== automatRef.current.gen) return;
    if (melde({ art: "bereit", marke }).feld.art !== "bereit") return;
    historyRef.current?.syncPresent(
      translationHistoryKey(stand.seite, original, lang),
      wert ?? "",
    );
    feldFuer(translationKey(original, lang));
    savedTranslation.current = wert;
    setTranslation(wert);
  };
  /** Eine Warteschlange je Schlüssel legt Korrekturen ab (lva#1249), für die
   *  ganze App dieselbe (lva#1256): eine neu eingehängte Ansicht kennt die
   *  offenen Texte der vorigen. */
  const ablage = appAblage;
  useEffect(
    () =>
      beiGespeichert((k, wert) => {
        const feld = feldSchluesselRef.current();
        if (
          feld &&
          feld.seite === k.seite &&
          feld.text === k.text &&
          feld.lang === k.lang
        )
          savedTranslation.current = wert;
      }),
    [],
  );
  /** „Erneut laden“ nach einem Lesefehler: schlägt neu nach. */
  const [leseVersuch, setLeseVersuch] = useState(0);
  // Lehnt der Kern den Text dieses Felds ab, zeigt es wieder seinen Stand; der
  // eigene Text steht auf der Rettungskarte (lva#1256).
  useEffect(
    () =>
      beiKonflikt((k) => {
        const feld = feldSchluesselRef.current();
        if (
          feld &&
          feld.seite === k.seite &&
          feld.text === k.text &&
          feld.lang === k.lang
        )
          setLeseVersuch((n) => n + 1);
      }),
    [],
  );
  /** Nutzeränderung an der Übersetzung (lva#1249): der einzige Weg, auf dem eine
   *  Korrektur vorgemerkt wird. Programmatisches Setzen legt nie ab. Gehört das
   *  Feld nicht zur Auswahl, wird die Änderung verworfen. */
  const korrigiere = (next: string, gen?: number) => {
    // Nur ein freigegebenes Feld nimmt Änderungen an, und ein Rückruf nur in
    // der Generation, in der er begann (lva#1256).
    if (!feldBereitJetzt(gen)) return false;
    setTranslation(next);
    // Ein Teilergebnis bleibt gesperrt (der Abschluss gibt nie beides zugleich
    // frei), also ist jede hier angenommene Änderung abzulegen (lva#1256).
    const k = feldSchluessel();
    if (!k) return true;
    // Gleich dem Gespeicherten genügt nur, wenn nichts Neueres offen ist: sonst
    // würde ein Zwischenstand (A → B → A) geschrieben.
    if (next === savedTranslation.current && ablage.offen(k) === null) return true;
    ablage.vormerken(k, next);
    return true;
  };
  const korrigiereRef = useRef(korrigiere);
  korrigiereRef.current = korrigiere;
  /** Einzige Lesefunktion für eine Übersetzung (lva#1249): zuerst die eigene
   *  Warteschlange, dann der Kern (mit Frist), am Ende noch einmal die
   *  Warteschlange, weil während des Wartens getippt worden sein kann. */
  const leseUebersetzung = leseUebersetzungApp;
  const leseUebersetzungRef = useRef(leseUebersetzung);
  leseUebersetzungRef.current = leseUebersetzung;
  const translating = automat.auftrag;
  const [dictating, setDictating] = useState(false);
  const [startingSeconds, setStartingSeconds] = useState(0);
  const [lastError, setLastError] = useState<string | null>(null);
  /** Fortschritt von Übersetzung/Zusammenfassung (Backend: Block für Block). */
  const [transformProgress, setTransformProgress] =
    useState<TransformProgress | null>(null);
  useEffect(() => {
    let last = 0;
    const un = listen<TransformProgress>("tts-transform-progress", (e) => {
      // KI-Textarbeit des Editor-Menüs zeigt ihren Fortschritt selbst.
      const p = e.payload as Absender & { kind?: string };
      if (p.kind === "assist") return;
      // Fortschritt einer Übersetzung zählt nur vom eigenen Auftrag.
      if (p.kind === "translation") {
        const a = auftragRef.current;
        if (!a || a.beendet || !vonAuftrag(a, p)) return;
      }
      setTransformProgress(e.payload);
      if (!resyncJob.current || Date.now() - last < 1000) return;
      last = Date.now();
      holeTeilstandRef.current();
    });
    return () => void un.then((off) => off());
  }, []);
  /** Übersetzung streamt: bisher gemeldete Abschnitte und der Schlüssel (Text+Sprache),
   *  zu dem sie gehören. Der Puffer lebt in einer Ref, damit Ereignisse ohne Render-Verzug eingehen. */
  const streamRef = useRef<TranslateStreamState>(emptyStream());
  const streamKey = useRef("");
  /** Geladener Stand, für den die laufende Übersetzung gestartet wurde (lva#1249). */
  const streamStand = useRef<Ladestand | null>(null);
  /** Ereignis-Listener werden einmal angelegt: sie prüfen über diese Ref. */
  const ladestandRef = useRef(ladestand);
  ladestandRef.current = ladestand;
  const giltNochRef = useRef(giltNoch);
  giltNochRef.current = giltNoch;
  /** Übersetzung aus der Zeit vor seitenbezogenen Korrekturen, nur angeboten. */
  const [fruehere, setFruehere] = useState<{
    stand: Ladestand;
    text: string;
    lang: string;
    translation: string;
    /** Übersetzung beim Anbieten: wird sie danach bearbeitet, entfällt das Angebot. */
    vorher: string;
    /** Freigabe beim Anbieten (lva#1256): nur in derselben wird übernommen. */
    gen: number;
  } | null>(null);
  const textRef = useRef("");
  const targetLangRef = useRef("");
  const translationRef = useRef("");
  const summaryRef = useRef("");
  /** Übersetzung gestoppt (Fehler/Abbruch), Teilergebnis steht: „Fortsetzen“ bietet sich an. */
  const translatePartial = teilDes(automat.feld);
  /** Hinweise zu Abschnitten, deren Marken nach dem zweiten Versuch nicht stimmen. */
  const [translateWarnings, setTranslateWarnings] = useState<string[]>([]);
  /** Übersetzung läuft im Hintergrund weiter, wir sind erst später dazugekommen:
   *  der Text wird aus dem Job nachgeführt statt aus Abschnitten aufgebaut. */
  const resyncJob = useRef(false);
  /** Die Wiedergabe wartet auf neuen Text der noch laufenden Übersetzung. */
  const [waitingForTranslation, setWaitingForTranslation] = useState(false);
  /** Zählt Sprechstarts/Stopps; alte Warteschleifen erkennen daran, dass sie überholt sind. */
  const speakToken = useRef(0);
  const speakFromRef = useRef<
    (charOffset: number, onlyOne: boolean) => Promise<void>
  >(async () => {});
  // Beim Schließen enden Warteschleifen der Wiedergabe-während-Übersetzung.
  useEffect(
    () => () => {
      speakToken.current += 1;
    },
    [],
  );
  /**
   * Der eine Übersetzungsauftrag dieser Ansicht (lva#1256). Ereignisse zählen
   * nur mit seiner Kennung (auch Cachetreffer, auch neben einer
   * Bibliotheksübersetzung). Sein Ende läuft immer und genau einmal durch
   * `schliesseAuftragAb`; danach liest der Leser (unten) die AKTUELLE Auswahl
   * neu und gibt das Feld erst dann frei oder lässt es gesperrt.
   */
  type Auftrag = {
    nr: number;
    stand: Ladestand;
    original: string;
    lang: string;
    /** Auftragsnummer des Kerns, sobald eine Statusantwort sie genannt hat. */
    kern: string | null;
    /** Eigene Startkennung (lva#1256), sonst null (fremder Auftrag). */
    jobId: string | null;
    /** Wartet `translateText` selbst auf die Rückgabe? Dann zählt sie, nicht
     *  das Ende-Ereignis (das kommt vorher und trägt keinen Text). */
    eigen: boolean;
    beendet: boolean;
    /** Ist ein Teil der Übersetzung im Feld angekommen? */
    hatTeil: boolean;
    /** Vom Kern gemeldetes Ende, während die eigene Rückgabe noch aussteht. */
    gemeldet?: Ergebnis;
  };
  type Ergebnis =
    | { ok: true; daten?: string }
    /** `unbestaetigt`: der Aufruf selbst scheiterte, der Auftrag kann weiterlaufen.
     *  `erzwungen`: ausdrücklich ohne bestätigten Stand freigegeben. */
    | {
        ok: false;
        fehler: string;
        unbestaetigt?: boolean;
        erzwungen?: boolean;
      };
  const auftragRef = useRef<Auftrag | null>(null);
  const auftragNr = useRef(0);
  /** Ende eines Auftrags, das der Leser noch auf seine Auswahl anwenden muss. */
  const abschlussRef = useRef<{
    auftrag: Auftrag;
    ergebnis: Ergebnis;
  } | null>(null);
  const [abschlussNr, setAbschlussNr] = useState(0);
  const wacheUhr = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(wacheUhr.current), []);
  /** Neue Statusabfrage des Lesers (Wiederholung mit wachsendem Abstand). */
  const [standVersuch, setStandVersuch] = useState(0);
  const standFehl = useRef({ auswahl: "", n: 0 });
  /** Auftrag, dessen Stand die Wache wiederholt nicht erfahren hat. */
  const [wacheUnsicher, setWacheUnsicher] = useState<number | null>(null);
  /** Auftrag, dessen Abbruch der Kern angenommen hat (für die Wache). Er
   *  setzt dort nur den Merker, der Auftrag endet erst nach seinem Block;
   *  gesperrt bleibt, bis „läuft nicht“ bestätigt ist. */
  const abgebrochenNr = useRef<number | null>(null);
  const [abbrechend, setAbbrechend] = useState(false);
  /** Kennung eines laufenden Auftrags aus einer Statusantwort des Kerns, mit
   *  seiner Seite, Sprache und seinem Original (lva#1256). Nur damit lässt er
   *  sich abbrechen. */
  const [bestaetigt, setBestaetigt] = useState<{
    jobId: string;
    seite: string | null;
    lang: string;
    original: string;
  } | null>(null);
  const vergissKennung = (original: string, lang: string) =>
    setBestaetigt((alt) =>
      alt?.original === original && alt.lang === lang ? null : alt,
    );
  /** Aus jeder Statusantwort; `undefined` (Abfrage gescheitert) sagt nichts. */
  const merkeKennung = (
    job: TranslateJob | null | undefined,
    original: string,
    lang: string,
  ) => {
    if (job === undefined) return;
    if (!job?.running) return vergissKennung(original, lang);
    const { jobId, pageId: seite } = job;
    if (!jobId) return;
    setBestaetigt((alt) =>
      alt?.jobId === jobId &&
      alt.seite === seite &&
      alt.lang === lang &&
      alt.original === original
        ? alt
        : { jobId, seite, lang, original },
    );
  };
  const neuerAuftrag = (
    stand: Ladestand,
    original: string,
    lang: string,
    eigen: boolean,
    jobId: string | null,
  ) => {
    const nr = ++auftragNr.current;
    auftragRef.current = {
      nr,
      stand,
      original,
      lang,
      kern: null,
      jobId,
      eigen,
      beendet: false,
      hatTeil: false,
    };
    return nr;
  };
  /** Gehört die Auswahl gerade zum Auftrag (Seite, Original, Sprache)? */
  const passtAuftrag = (a: Auftrag) =>
    giltNochRef.current(a.stand) &&
    textRef.current === a.original &&
    targetLangRef.current === a.lang;
  const gehoertZumAuftrag = (p: Absender | null | undefined) => {
    const a = auftragRef.current;
    return !!a && !a.beendet && vonAuftrag(a, p) && passtAuftrag(a);
  };
  /** Die Nummer eines laufenden Auftrags aus der Statusantwort übernehmen.
   *  Ein verfolgter fremder Auftrag behält seine erste. */
  const merkeNummer = (a: Auftrag, job: TranslateJob | null | undefined) => {
    if (job?.running && job.jobId && (a.jobId !== null || a.kern === null))
      a.kern = job.jobId;
  };
  /** DER eine Abschluss: Erfolg, Abbruch, Fehler, geworfenes `Error` und Frist
   *  laufen hierher. Er beendet den Auftragszustand, hält das Feld gesperrt und
   *  lässt den Leser die aktuelle Auswahl neu lesen; erst der gibt frei. */
  const schliesseAuftragAb = (nr: number, ergebnis: Ergebnis) => {
    const a = auftragRef.current;
    if (!a || a.nr !== nr || a.beendet) return;
    a.beendet = true;
    window.clearTimeout(wacheUhr.current);
    setWacheUnsicher(null);
    melde({ art: "auftragEnde" });
    leseNr.current += 1;
    resyncJob.current = false;
    streamKey.current = "";
    streamStand.current = null;
    setTransformProgress(null);
    const passt = passtAuftrag(a);
    if (ergebnis.ok || !ergebnis.unbestaetigt) {
      if (a.jobId) erledigeStart(a.jobId);
      vergissKennung(a.original, a.lang);
      melde({ art: "abbruchErledigt" });
    }
    if (!ergebnis.ok && ergebnis.fehler === TRANSFORM_CANCELLED) {
      // Erzwungen ist nicht „abgebrochen“: dafür steht der eigene Hinweis.
      if (passt && !ergebnis.erzwungen)
        toast.info(t("tts.transform.cancelled"));
    } else if (!ergebnis.ok && !(passt && a.hatTeil)) {
      // Mit Teilstand zeigt der Leser den Fehler dort an.
      setLastError(ergebnis.fehler);
    }
    // Die Fassung liegt im Zwischenspeicher, auch wenn gerade anderes offen ist.
    if (
      ergebnis.ok &&
      (a.stand.seite === textSeite.current || textRef.current === a.original)
    )
      addTranslatedLang(a.lang);
    abschlussRef.current = { auftrag: a, ergebnis };
    setAbschlussNr((n) => n + 1);
  };
  const schliesseAuftragAbRef = useRef(schliesseAuftragAb);
  schliesseAuftragAbRef.current = schliesseAuftragAb;
  const gehoertZumAuftragRef = useRef(gehoertZumAuftrag);
  gehoertZumAuftragRef.current = gehoertZumAuftrag;
  const laufenderAuftrag = () =>
    auftragRef.current && !auftragRef.current.beendet
      ? auftragRef.current
      : null;
  /** Frühe Statusabfrage zu einem Auftrag, nur für seine Kennung. */
  const bestaetigeAuftrag = (nr: number) => {
    const a = auftragRef.current;
    if (!a || a.nr !== nr || a.beendet) return;
    void mitFrist(
      commands.ttsTranslateJob(
        a.original,
        a.lang,
        a.jobId,
        a.stand.seite,
        erwartetFuer(a.jobId),
      ),
      WACHE_ABFRAGE_FRIST_MS,
    ).then(
      (job) => {
        if (auftragRef.current !== a || a.beendet) return;
        merkeNummer(a, job);
        merkeKennung(job, a.original, a.lang);
      },
      () => {},
    );
  };
  /** Gehört der laufende bzw. bestätigte Auftrag zu einer anderen Seite oder
   *  Sprache? Dann gibt es hier keinen Abbruch. */
  const abbruchFremd = () => {
    const a = laufenderAuftrag();
    const seite = activePageRef.current;
    const lang = targetLangRef.current;
    return (
      (!!a && (a.stand.seite !== seite || a.lang !== lang)) ||
      (!!bestaetigt &&
        (bestaetigt.seite !== seite || bestaetigt.lang !== lang))
    );
  };
  /** Kennung, mit der sich HIER abbrechen lässt, sonst null. */
  const abbruchKennung = () => {
    if (!bestaetigt || abbruchFremd()) return null;
    const original = laufenderAuftrag()?.original ?? textRef.current;
    return bestaetigt.original === original ? bestaetigt.jobId : null;
  };
  /** Startkennung eines eigenen, noch offenen Starts dieser Auswahl: auch ohne
   *  bestätigten Auftrag lässt er sich damit abbrechen (der Kern sperrt sie). */
  const eigeneStartKennung = () => {
    if (abbruchFremd()) return null;
    const a = laufenderAuftrag();
    if (a) return a.jobId;
    const lang = targetLangRef.current;
    return offenerStartFuer(textRef.current, lang)?.jobId ?? null;
  };
  /** Abbruch des benannten Auftrags. Läuft er nicht mehr, meldet der Kern
   *  `job_mismatch` und bricht nichts ab. Ein eigener Start wird vorher
   *  widerrufen: dann beginnt er auch nicht mehr, wenn er später ankommt. */
  const sendeAbbruch = async (
    jobId: string,
    eigen: OffenerStart | null,
  ): Promise<boolean> => {
    let fehler: string | null = null;
    let widerrufen = false;
    if (eigen) {
      eigen.widerrufen = true;
      widerrufen = await mitFrist(
        commands.ttsTranslateRevoke(
          eigen.seite,
          eigen.original,
          eigen.lang,
          eigen.jobId,
        ),
        WACHE_ABFRAGE_FRIST_MS,
      ).then(
        (r) => r.status === "ok",
        () => false,
      );
    }
    try {
      const result = await mitFrist(
        commands.ttsTransformCancel("translation", jobId),
        WACHE_ABFRAGE_FRIST_MS,
      );
      if (result.status === "error") fehler = result.error;
    } catch {
      fehler = "";
    }
    if (fehler === null) return true;
    // Noch nicht angekommen und widerrufen: es gibt nichts abzubrechen.
    if (fehler === JOB_MISMATCH && widerrufen && !bestaetigt) return true;
    if (fehler !== JOB_MISMATCH) {
      toast.error(t("tts.translationStatus.cancelFailed"));
      return false;
    }
    toast.error(t("tts.translationStatus.jobMismatch"));
    setBestaetigt((alt) => (alt?.jobId === jobId ? null : alt));
    const a = laufenderAuftrag();
    if (a) bestaetigeAuftrag(a.nr);
    else setStandVersuch((n) => n + 1);
    return false;
  };
  /** Wiederherstellung, wenn der Stand ausbleibt. Der angenommene Abbruch gibt
   *  noch nichts frei: erst das bestätigte Ende. */
  const brichAuftragAb = async () => {
    const jobId = abbruchKennung() ?? eigeneStartKennung();
    if (!jobId) return;
    const laufend = laufenderAuftrag();
    const auswahl = auswahlRef.current;
    const original = laufend?.original ?? textRef.current;
    const lang = laufend?.lang ?? targetLangRef.current;
    const start = laufend
      ? laufend.jobId
      : (offenerStartFuer(original, lang)?.jobId ?? null);
    const eigen = start ? offenerStart(start) : null;
    const seite = laufend?.stand.seite ?? eigen?.seite ?? activePageRef.current;
    setAbbrechend(true);
    if (!(await sendeAbbruch(jobId, eigen))) {
      setAbbrechend(false);
      return;
    }
    melde({ art: "abbruchAngenommen", auswahl });
    abgebrochenNr.current = laufend?.nr ?? null;
    const job = await mitFrist(
      commands.ttsTranslateJob(
        original,
        lang,
        start,
        seite || null,
        erwartetFuer(start),
      ),
      WACHE_ABFRAGE_FRIST_MS,
    ).catch(() => undefined);
    setAbbrechend(false);
    merkeKennung(job, original, lang);
    // Beim eigenen Aufruf sagt „kein Auftrag“ noch nichts: er kann erst
    // entstehen. Dann entscheiden Rückgabe oder Wache.
    if (laufend && job !== undefined && !job?.running) {
      if (job || !laufend.eigen)
        schliesseAuftragAbRef.current(
          laufend.nr,
          job && !job.error
            ? { ok: true }
            : { ok: false, fehler: job?.error ?? TRANSFORM_CANCELLED },
        );
    } else if (!laufend) setStandVersuch((n) => n + 1);
  };
  /** Ausweg bei dauerhaft gestörtem Kern: ein ausdrücklicher zweiter Schritt
   *  nach dem angenommenen Abbruch. Er beendet nur das Warten; das Feld bleibt
   *  gekennzeichnet und gesperrt, bis der Stand bestätigt ist. */
  const gibUnbestaetigtFrei = () => {
    if (abbruchFremd()) return;
    const a = laufenderAuftrag();
    const original = a?.original ?? textRef.current;
    const lang = a?.lang ?? targetLangRef.current;
    const vorher = automatRef.current;
    const nachher = melde({
      art: "ungeprueftFrei",
      auswahl: auswahlRef.current,
      schluessel: markSchluessel(original, lang),
    });
    if (nachher === vorher) return;
    if (a)
      schliesseAuftragAbRef.current(a.nr, {
        ok: false,
        fehler: TRANSFORM_CANCELLED,
        unbestaetigt: true,
        erzwungen: true,
      });
    else setStandVersuch((n) => n + 1);
  };
  /** Wache über den Auftrag: kommt weder die Rückgabe noch das Ende-Ereignis
   *  (verloren, hängt), fragt sie beim Kern nach und schließt selbst ab. Nur
   *  ein bestätigtes Ende schließt ab: eine gescheiterte Abfrage sagt nichts,
   *  das Feld bleibt gesperrt und sie fragt mit wachsendem Abstand weiter. */
  const starteWache = (nr: number) => {
    let gescheitert = 0;
    let ohneAuftrag = 0;
    let unbekannt = 0;
    const weiter = () => {
      wacheUhr.current = window.setTimeout(
        () => void pruefe(),
        Math.min(
          WACHE_ABSTAND_MS * 2 ** Math.max(gescheitert, unbekannt),
          WACHE_ABSTAND_MAX_MS,
        ),
      );
    };
    const pruefe = async () => {
      const a = auftragRef.current;
      if (!a || a.nr !== nr || a.beendet) return;
      let job: TranslateJob | null | undefined;
      try {
        job = await mitFrist(
          commands.ttsTranslateJob(
            a.original,
            a.lang,
            a.jobId,
            a.stand.seite,
            erwartetFuer(a.jobId),
          ),
          WACHE_ABFRAGE_FRIST_MS,
        );
      } catch {
        job = undefined;
      }
      if (auftragRef.current !== a || a.beendet) return;
      // Läuft inzwischen ein anderer Auftrag, ist der verfolgte fremde zu Ende.
      if (!a.jobId && job?.running && a.kern && job.jobId !== a.kern) {
        schliesseAuftragAbRef.current(nr, { ok: true });
        return;
      }
      merkeNummer(a, job);
      merkeKennung(job, a.original, a.lang);
      const ende = (ergebnis: Ergebnis) =>
        schliesseAuftragAbRef.current(nr, ergebnis);
      if (job === undefined) {
        // Das Ende-Ereignis hat es schon bestätigt, nur der Aufruf hängt.
        if (a.gemeldet) {
          ende(a.gemeldet);
          return;
        }
        gescheitert += 1;
        if (gescheitert >= 2) setWacheUnsicher(nr);
      } else if (a.jobId && !job) {
        // Der Kern kennt die Startkennung noch nicht: kein Beleg für
        // Stillstand. Gesperrt bleiben, sichtbar machen, weiter fragen.
        gescheitert = 0;
        unbekannt += 1;
        if (unbekannt >= WACHE_BEENDET_MAX) setWacheUnsicher(nr);
      } else {
        gescheitert = 0;
        unbekannt = 0;
        setWacheUnsicher(null);
        if (job?.running) ohneAuftrag = 0;
        else if (!a.eigen || (job && abgebrochenNr.current === nr)) {
          ende(job?.error ? { ok: false, fehler: job.error } : { ok: true });
          return;
        } else {
          // Beendet, aber der eigene Aufruf hat noch nicht geantwortet: ihm
          // Zeit lassen (er bringt den Text mit).
          ohneAuftrag += 1;
          if (ohneAuftrag >= WACHE_BEENDET_MAX) {
            ende(
              job?.error ? { ok: false, fehler: job.error } : { ok: true },
            );
            return;
          }
        }
      }
      weiter();
    };
    window.clearTimeout(wacheUhr.current);
    weiter();
  };
  /** Auftragsstart (Übersetzen und Wiederaufnahme): Feld sperren, laufende
   *  Lesungen entwerten, Wache stellen. */
  const beginneAuftrag = (
    stand: Ladestand,
    original: string,
    lang: string,
    eigen: boolean,
    jobId: string | null,
  ) => {
    melde({
      art: "auftrag",
      wahl: { seite: stand.seite ?? "", nr: stand.nr, original, lang },
    });
    leseNr.current += 1;
    abschlussRef.current = null;
    const nr = neuerAuftrag(stand, original, lang, eigen, jobId);
    streamKey.current = translationKey(original, lang);
    streamStand.current = stand;
    streamRef.current = emptyStream();
    resyncJob.current = false;
    setWacheUnsicher(null);
    setBestaetigt(null);
    abgebrochenNr.current = null;
    starteWache(nr);
    return nr;
  };
  /** Teilstand der laufenden Übersetzung nachführen (Wiederaufnahme, Rückkehr).
   *  Jede Anfrage trägt beim SENDEN Auftrag und Folge; eine überholte Antwort
   *  verfällt, ein älterer Stand springt nicht zurück (lva#1256). */
  const teilFolge = useRef(0);
  const teilAngewandt = useRef(0);
  const holeTeilstand = () => {
    const a = auftragRef.current;
    if (!a || a.beendet) return;
    const folge = ++teilFolge.current;
    void fetchTranslateJob(a.original, a.lang, a.jobId, a.stand.seite).then(
      (job) => {
        if (job && auftragRef.current === a) {
          merkeNummer(a, job);
          merkeKennung(job, a.original, a.lang);
        }
        if (
          auftragRef.current !== a ||
          a.beendet ||
          folge < teilAngewandt.current ||
          !resyncJob.current ||
          !job?.partial ||
          (!a.jobId && job.jobId !== a.kern) ||
          !passtAuftrag(a)
        )
          return;
        teilAngewandt.current = folge;
        a.hatTeil = true;
        feldFuer(streamKey.current);
        savedTranslation.current = job.partial;
        setTranslation(job.partial);
      },
    );
  };
  const holeTeilstandRef = useRef(holeTeilstand);
  holeTeilstandRef.current = holeTeilstand;

  useEffect(() => {
    // Nur Ereignisse des eigenen Auftrags, erkannt an seiner Nummer (lva#1256).
    const matches = (payload: unknown) =>
      gehoertZumAuftragRef.current(payload as Absender | null);
    const unStart = listen("tts-translate-start", (e) => {
      if (!matches(e.payload)) return;
      meldeRef.current({ art: "sperren" });
      streamRef.current = emptyStream();
      savedTranslation.current = "";
      feldFuer(streamKey.current);
      setTranslation("");
      setTab("translation");
    });
    const unChunk = listen<TranslateChunk>("tts-translate-chunk", (e) => {
      if (!matches(e.payload) || resyncJob.current) return;
      streamRef.current = addChunk(streamRef.current, e.payload);
      const next = streamText(streamRef.current);
      if (next && auftragRef.current) auftragRef.current.hatTeil = true;
      // Nie als „gespeichert“ zurückschreiben: Teilergebnisse gehören nicht in den Zwischenspeicher.
      savedTranslation.current = next;
      feldFuer(streamKey.current);
      setTranslation(next);
    });
    return () => {
      void unStart.then((off) => off());
      void unChunk.then((off) => off());
    };
  }, []);
  // Hintergrund-Übersetzung: Ende melden und beim Öffnen einen laufenden Job wieder aufnehmen.
  useEffect(() => {
    const un = listen<
      Absender & {
        ok: boolean;
        lang?: string;
        error?: string | null;
        warnings?: unknown[] | null;
      }
    >("tts-translate-done", (e) => {
      const { ok, error, warnings } = e.payload;
      // Nur das Ende des eigenen Auftrags zählt (lva#1256); ein fremder oder
      // früherer Auftrag löst hier nichts, auch nicht bei gleicher Vorlage.
      const a = auftragRef.current;
      if (!a || a.beendet || !vonAuftrag(a, e.payload)) return;
      setTranslateWarnings((warnings ?? []).map(warningText));
      const ergebnis: Ergebnis = ok
        ? { ok: true }
        : { ok: false, fehler: error ?? "" };
      // Wartet `translateText` selbst, gilt dessen Rückgabe (einmal, mit Text).
      if (a.eigen) {
        a.gemeldet = ergebnis;
        return;
      }
      schliesseAuftragAbRef.current(a.nr, ergebnis);
    });
    return () => void un.then((off) => off());
  }, []);
  /** Piper mit Spracherkennung: die Stimme, die den Text des Reiters WIRKLICH liest. */
  const [piperReader, setPiperReader] = useState<string | null>(null);
  /** Sprecher tauschen: Stimmen mit Sprache, Fenster, Vorbelegung. */
  const [swapOpen, setSwapOpen] = useState(false);
  const [langVoices, setLangVoices] = useState<LangVoice[]>([]);
  const [swapInitial, setSwapInitial] = useState<Record<string, string>>({});
  /** Der Vorlesetext wurde an der Zeichengrenze gekappt. */
  const [truncated, setTruncated] = useState<{
    limit: number;
    total: number;
  } | null>(null);
  // Anfangswerte aus der Sitzung: nach der Rückkehr aus einem anderen
  // App-Bereich steht sofort, was gerade gelesen wird.
  const [speakProgress, setSpeakProgress] = useState<{
    position: number;
    total: number;
  } | null>(() => (readerSession.active ? readerSession.progress : null));
  /** Fortschritt ohne Render-Verzug — der Listener setzt ihn sofort. */
  const speakProgressRef = useRef(speakProgress);
  speakProgressRef.current = speakProgress;
  const [currentSentence, setCurrentSentence] = useState<string | null>(
    () => (readerSession.active ? readerSession.sentence : null),
  );
  /** Nullbasierter Index des Satzes, der gerade zu hoeren ist (fuer den Zaehler "Satz n/m"). */
  const [currentIndex, setCurrentIndex] = useState<number | null>(
    () => (readerSession.active ? readerSession.index : null),
  );
  /** Start und Dauer des hörbaren Satzes: Zeit und Umblättern laufen damit
   *  sekundengenau mit, nicht nur Satz für Satz. */
  const [sentenceStart, setSentenceStart] = useState<SentenceStart | null>(() => (readerSession.active ? readerSession.sentenceStart : null));
  // Die Seite ist die Quelle, solange sie offen ist; ausgehängt schreibt
  // readerSession.ts die Ereignisse selbst mit.
  useEffect(() => {
    if (!readerSession.active) return;
    readerSession.progress = speakProgress;
    readerSession.sentence = currentSentence;
    readerSession.index = currentIndex;
    readerSession.sentenceStart = sentenceStart;
  }, [speakProgress, currentSentence, currentIndex, sentenceStart]);
  const [saving, setSaving] = useState(false);
  const [exportProgress, setExportProgress] = useState<{
    position: number;
    total: number;
  } | null>(null);
  /** Geschaetzte Restdauer des Exports in Sekunden; null = noch zu frueh. */
  const [exportEta, setExportEta] = useState<number | null>(null);
  /** Letzter Messpunkt (Zeit + Satzposition) der Restzeit-Schaetzung. */
  const exportTick = useRef<{ time: number; position: number } | null>(null);
  /** Geglaetteter Mittelwert der Zeit je Satz in Millisekunden. */
  const exportPerSentence = useRef<number | null>(null);
  /** Der Pfad, den der Lauf TATSAECHLICH schreibt (Endung nach Format). */
  const exportPath = useRef<string | null>(null);
  const startingTimer = useRef<number | null>(null);

  useEffect(() => {
    ensureReaderSessionListeners();
    commands.ttsServerStatus().then((r) => {
      if (r.status === "ok") setStatus(r.data);
    });
    const un = listen<TtsStatus>("tts-state-changed", (e) => {
      setStatus(e.payload);
      if (e.payload.phase === "error" && e.payload.message) {
        setLastError(e.payload.message);
      } else if (
        e.payload.phase === "ready" ||
        e.payload.phase === "speaking"
      ) {
        setLastError(null);
      }
    });
    const unExport = listen<{
      position: number;
      total: number;
      cancelled: boolean;
    }>("tts-export-progress", (e) => {
      const { position, total, cancelled } = e.payload;
      if (cancelled || (total > 0 && position >= total)) {
        setSaving(false);
        setExportProgress(null);
        setExportEta(null);
        exportTick.current = null;
        exportPerSentence.current = null;
        // Fertige Datei: die Dateileiste rechts soll sie sofort zeigen.
        window.dispatchEvent(new CustomEvent("lv-files-changed"));
        // Der Pfad kommt vom Befehl, nicht aus dem Dialog: bei MP3 hat der
        // Lauf die Endung korrigiert, und die Meldung soll die Datei nennen,
        // die es wirklich gibt.
        if (!cancelled && exportPath.current) {
          toast.success(t("tts.exportSaved", { path: exportPath.current }));
        }
        exportPath.current = null;
        return;
      }
      setExportProgress({ position, total });
      // Restzeit: Zeit je Satz messen, glaetten, hochrechnen. Der erste Satz
      // traegt die Ladezeit des Modells — deshalb wird erst ab dem zweiten
      // Satz ueberhaupt etwas angezeigt.
      const now = performance.now();
      const last = exportTick.current;
      if (last && position > last.position) {
        const perSentence = (now - last.time) / (position - last.position);
        exportPerSentence.current =
          exportPerSentence.current === null
            ? perSentence
            : exportPerSentence.current * (1 - ETA_SMOOTHING) +
              perSentence * ETA_SMOOTHING;
      }
      exportTick.current = { time: now, position };
      const remaining = total - position;
      setExportEta(
        position >= 2 && exportPerSentence.current !== null && remaining > 0
          ? (exportPerSentence.current * remaining) / 1000
          : null,
      );
    });
    const unExportError = listen<{ message: string }>(
      "tts-export-error",
      (e) => {
        setSaving(false);
        setExportProgress(null);
        setExportEta(null);
        exportTick.current = null;
        exportPerSentence.current = null;
        exportPath.current = null;
        setLastError(e.payload.message);
      },
    );
    const unProgress = listen<{ position: number; total: number }>(
      "tts-speak-progress",
      (e) => {
        // Verdeckt (KeepAlive) und nicht unsere Wiedergabe (Aufnahmen liest):
        // nichts mitschreiben, sonst stünde nach der Rückkehr Fremdes markiert.
        if (!sectionActiveRef.current && !readerSession.active) return;
        // Sofort, nicht erst beim Rendern: das Ende der Sitzung kann vor dem
        // Render des letzten Fortschritts ankommen (Buchteile, lva#150).
        speakProgressRef.current = e.payload;
        setSpeakProgress(e.payload);
        // Nach einem Sprung oder einem fertigen Satz gilt der alte Satz nicht mehr.
        setCurrentIndex((index) =>
          index === null
            ? null
            : (sentenceAfterProgress({ index }, e.payload.position)?.index ??
              null),
        );
      },
    );
    const unSentence = listen<{
      context: string;
      index?: number;
      text: string;
      duration_ms?: number;
      speech_ms?: unknown;
      pieces_ms?: unknown;
    }>("tts-current-sentence", (e) => {
      if (e.payload.context !== "speak") return;
      if (!sectionActiveRef.current && !readerSession.active) return;
      setSentenceStart({
        index: typeof e.payload.index === "number" ? e.payload.index : null,
        at: performance.now(),
        ms: e.payload.duration_ms ?? 0,
        speech: cleanSpans(e.payload.speech_ms, e.payload.duration_ms),
        pieces: cleanPieces(e.payload.pieces_ms, e.payload.duration_ms),
      });
      setCurrentSentence(e.payload.text);
      setCurrentIndex(
        typeof e.payload.index === "number" ? e.payload.index : null,
      );
    });
    // Jedes weitere Stück des Satzes setzt die Uhr am echten Start nach.
    const unPiece = listen<{
      context: string;
      index?: number;
      offset_ms?: number;
    }>("tts-sentence-piece", (e) => {
      if (e.payload.context !== "speak") return;
      if (!sectionActiveRef.current && !readerSession.active) return;
      const now = performance.now();
      setSentenceStart((prev) => sentencePieceStarted(prev, e.payload, now));
    });
    // Eine Kuerzung darf nicht stumm bleiben: sonst hoert das Vorlesen
    // mitten im Text auf, ohne dass irgendwo steht, warum.
    const unTruncated = listen<{ limit: number; total: number }>(
      "tts-text-truncated",
      (e) => setTruncated(e.payload),
    );
    return () => {
      un.then((f) => f());
      unExport.then((f) => f());
      unExportError.then((f) => f());
      unProgress.then((f) => f());
      unSentence.then((f) => f());
      unPiece.then((f) => f());
      unTruncated.then((f) => f());
    };
  }, []);

  // Beim Wechsel der Sprache (oder des Originaltexts) zeigen, was schon da
  // ist — ohne eine neue Uebersetzung anzustossen. Genau dafuer liegt der
  // Zwischenspeicher auf Platte: hin und her schalten kostet nichts.
  //
  // Das ist der EINE Leser (lva#1256): auch nach dem Ende eines Auftrags liest
  // nur er, für die dann aktuelle Auswahl, und nur er gibt das Feld frei.
  // Freigegeben wird nur, was bestätigt ist: zuerst der Auftragsstand (auch
  // beim ersten Laden und bei der Rückkehr), dann die Ablage. Ein unbekannter
  // Stand hält das Feld gesperrt und wird mit wachsendem Abstand erneut
  // abgefragt; ein inzwischen fertiger Auftrag wird dabei mitgelesen. Eine
  // gekennzeichnete Auswahl wird so lange nur lesend gezeigt.
  const auswahlRef = useRef("");
  useEffect(() => {
    let abandoned = false;
    const lesung = ++leseNr.current;
    // Ein Teilstand gehört zur Auswahl, für die er entstand.
    const auswahl = `${pageLoadTick}\u0000${targetLang}\u0000${text}`;
    const neueAuswahl = auswahlRef.current !== auswahl;
    auswahlRef.current = auswahl;
    const stand = ladestand();
    // Jeder Wechsel von Seite, Original oder Sprache sperrt das Feld, bis die
    // Abfrage für genau diese Auswahl gelungen ist (lva#1256). Aufheben kann
    // diese Sperre nur diese Lesung.
    const marke = melde({
      art: "pruefen",
      wahl:
        text.trim() && pageLoaded.current && stand.seite !== null
          ? {
              seite: stand.seite,
              nr: stand.nr,
              original: text,
              lang: targetLang,
            }
          : null,
      neu: neueAuswahl,
    }).gen;
    if (!text.trim()) {
      abschlussRef.current = null;
      setTranslation(null);
      return;
    }
    setFruehere(null);
    // Erst nach dem Laden nachschlagen, und nach jedem Laden neu (lva#1249).
    if (!pageLoaded.current) return;
    // Ein beendeter Auftrag für genau diese Auswahl: sein Ergebnis gilt hier.
    // Ist inzwischen anderes gewählt, ist er erledigt (die Fassung liegt im
    // Zwischenspeicher und erscheint beim Zurückschalten).
    const offen = abschlussRef.current;
    const ende =
      offen &&
      offen.auftrag.stand.seite === stand.seite &&
      offen.auftrag.stand.nr === stand.nr &&
      offen.auftrag.original === text &&
      offen.auftrag.lang === targetLang
        ? offen
        : null;
    if (offen && !ende) abschlussRef.current = null;
    const gilt = () =>
      !abandoned && lesung === leseNr.current && giltNoch(stand);
    let frist: number | undefined;
    let wiederholung: number | undefined;
    const lies = () => {
      // Eine frühere Übersetzung ohne Seite nur anbieten. Auch neben einer
      // maschinellen Fassung; eine eigene Korrektur der Seite schließt sie aus
      // (prüft der Kern). Mit Frist, damit ein hängendes Angebot nichts sperrt.
      const fruehereFrage = async () =>
        stand.seite && !ende
          ? await mitFrist(
              commands.ttsEarlierTranslation(stand.seite, text, targetLang),
              5000,
            ).catch(() => null)
          : null;
      // Antwortet der Kern nicht rechtzeitig, bleibt das Feld gesperrt und zeigt
      // „Erneut laden“; eine späte Antwort wird trotzdem übernommen.
      frist = window.setTimeout(() => {
        if (!gilt()) return;
        melde({
          art: "lesefehler",
          fehler: t("tts.translationLookupTimeout"),
        });
      }, 15000);
      const abfrage = Promise.all([
        leseUebersetzung(stand.seite, text, targetLang).finally(() =>
          window.clearTimeout(frist),
        ),
        fruehereFrage(),
      ]);
      void abfrage.then(([gelesen, altAngebot]) => {
        if (!gilt()) return;
        if (!gelesen.ok) {
          // Nicht lesbar ist nicht „nicht da“: das Feld bleibt gesperrt, bis ein
          // erneuter Versuch gelingt (lva#1249).
          melde({ art: "lesefehler", fehler: gelesen.fehler });
          return;
        }
        melde({ art: "lesefehler", fehler: null });
        const hit = gelesen.wert;
        // Ein noch offener Text der Warteschlange ist kein Anlass für ein Angebot.
        const alt =
          stand.seite &&
          ablage.offen({ seite: stand.seite, text, lang: targetLang }) !== null
            ? null
            : altAngebot;
        if (!gilt()) return;
        if (
          automatRef.current.auftrag &&
          streamStand.current !== null &&
          streamStand.current.nr === stand.nr &&
          streamKey.current === translationKey(text, targetLang)
        ) {
          // Zurück zur laufenden Übersetzung: zwischenzeitlich verpasste Abschnitte
          // holt der Auftragsstand nach (statt einer Lücke im Puffer).
          resyncJob.current = true;
          holeTeilstandRef.current();
          return;
        }
        // Der Ganztext der Rückgabe nur, falls das Ablegen im Kern scheiterte.
        const wert =
          hit ?? (ende?.ergebnis.ok ? (ende.ergebnis.daten ?? null) : null);
        const gescheitert = ende && !ende.ergebnis.ok ? ende : null;
        if (wert === null) {
          // Teilstand ohne gespeicherte Fassung: nur zeigen und kopieren,
          // gesperrt; „Fortsetzen“ bietet sich an.
          if (gescheitert?.auftrag.hatTeil) {
            const { fehler } = gescheitert.ergebnis as { fehler: string };
            const abgebrochen = fehler === TRANSFORM_CANCELLED;
            abschlussRef.current = null;
            melde({
              art: "teilstand",
              marke,
              teil: {
                kind: abgebrochen ? "cancelled" : "error",
                message: abgebrochen ? "" : fehler,
              },
            });
            addTranslatedLang(targetLang);
            return;
          }
          const vorher = teilDes(automatRef.current.feld);
          if (!neueAuswahl && vorher) {
            melde({ art: "teilstand", marke, teil: vorher });
            return;
          }
        }
        abschlussRef.current = null;
        // Geladen, nicht bearbeitet: Text, Freigabe und Verlauf in einem Schritt.
        gibFeldFrei(marke, stand, text, targetLang, wert);
        if (wert) addTranslatedLang(targetLang);
        if (ende) {
          if (!ende.ergebnis.ok) {
            if (
              ende.auftrag.hatTeil &&
              ende.ergebnis.fehler !== TRANSFORM_CANCELLED
            )
              setLastError(ende.ergebnis.fehler);
            return;
          }
          setTab("translation");
          // Die Sprecher des Originals stehen noch drin: Stimmen der Zielsprache
          // vorschlagen, sobald es Sprecher gibt.
          if (wert && speakersInTextRef.current(wert))
            void openSpeakerSwapRef.current(wert);
          return;
        }
        if (alt && alt !== wert)
          setFruehere({
            stand,
            text,
            lang: targetLang,
            translation: alt,
            vorher: wert ?? "",
            gen: automatRef.current.gen,
          });
      });
    };
    /** Ein laufender Auftrag dieser Auswahl: ihm folgen. */
    const uebernimm = (job: TranslateJob, jobId: string | null) => {
      beginneAuftrag(stand, text, targetLang, false, jobId);
      if (auftragRef.current) merkeNummer(auftragRef.current, job);
      resyncJob.current = true;
      feldFuer(streamKey.current);
      const teil = job.partial ?? "";
      if (teil && auftragRef.current) auftragRef.current.hatTeil = true;
      savedTranslation.current = teil;
      setTranslation(teil);
      setTab("translation");
    };
    // Bekannt ist der Stand beim eigenen laufenden Auftrag (dann holt die
    // Lesung nur den Teilstand) und nach einem vom Kern bestätigten Ende. Sonst,
    // und bei gekennzeichneter Auswahl immer, wird er zuerst erfragt.
    const eigenerLaeuft =
      automatRef.current.auftrag &&
      streamStand.current?.nr === stand.nr &&
      streamKey.current === translationKey(text, targetLang);
    // Eigener, noch offener Start dieser Auswahl: nur die Auskunft zu genau
    // seiner Kennung zählt (lva#1256).
    const start = offenerStartFuer(text, targetLang)?.jobId ?? null;
    const endeBestaetigt =
      !start &&
      !!ende &&
      !(!ende.ergebnis.ok && ende.ergebnis.unbestaetigt);
    const spaeter = (ms: number) => {
      wiederholung = window.setTimeout(() => setStandVersuch((n) => n + 1), ms);
    };
    const markiert = automatRef.current.ungeprueft.has(
      markSchluessel(text, targetLang),
    );
    /** Gekennzeichnet: den abgelegten Text zeigen, ohne das Feld freizugeben. */
    const zeigeNurLesend = () =>
      void leseUebersetzung(stand.seite, text, targetLang).then((gelesen) => {
        if (!gilt() || !gelesen.ok || gelesen.wert === null) return;
        feldFuer(translationKey(text, targetLang));
        savedTranslation.current = gelesen.wert;
        setTranslation(gelesen.wert);
      });
    if (eigenerLaeuft) {
      melde({ art: "folgt" });
      lies();
    } else if (endeBestaetigt && !markiert) {
      melde({ art: "stillstand" });
      lies();
    } else {
      /** Kein Stand (Abfrage gescheitert oder Start noch unbekannt). */
      const unbekannt = () => {
        const n =
          standFehl.current.auswahl === auswahl ? standFehl.current.n : 0;
        standFehl.current = { auswahl, n: n + 1 };
        if (markiert) zeigeNurLesend();
        else melde({ art: "standUnbekannt" });
        spaeter(Math.min(WACHE_ABSTAND_MS * 2 ** n, WACHE_ABSTAND_MAX_MS));
      };
      void mitFrist(
        // Erst anmelden: damit verfallen Startabsichten von vor dem Neuladen.
        uiSitzung().then(() =>
          commands.ttsTranslateJob(
            text,
            targetLang,
            start,
            stand.seite,
            erwartetFuer(start),
          ),
        ),
        WACHE_ABFRAGE_FRIST_MS,
      ).then(
        (job) => {
          if (!gilt()) return;
          if (start && !job) return unbekannt();
          standFehl.current = { auswahl, n: 0 };
          if (start && !job?.running) erledigeStart(start);
          if (job?.running && !automatRef.current.auftrag) {
            uebernimm(job, start);
            // Nach dem Start: der verwirft die Kennung des vorigen Auftrags.
            merkeKennung(job, text, targetLang);
            return;
          }
          merkeKennung(job, text, targetLang);
          if (!job?.running) {
            melde({ art: "abbruchErledigt" });
            melde({ art: "stillstand" });
            return lies();
          }
          // Ein Auftrag dieser Auswahl neben dem eigenen: abwarten.
          melde({ art: "standBekannt" });
          spaeter(WACHE_ABSTAND_MS);
        },
        () => {
          if (gilt()) unbekannt();
        },
      );
    }
    return () => {
      abandoned = true;
      window.clearTimeout(frist);
      window.clearTimeout(wiederholung);
    };
  }, [text, targetLang, pageLoadTick, leseVersuch, abschlussNr, standVersuch]);

  // Seitenliste laden; ohne gueltige aktive Seite wird die erste offen.
  const reloadPages = useCallback(async () => {
    const result = await commands.pagesList();
    if (result.status !== "ok") return;
    setPages(result.data);
    if (!result.data.some((p) => p.id === activePage)) {
      // Leer, wenn alle Seiten mit ihrem Buch im Papierkorb liegen (lva#365).
      setActivePage(result.data[0]?.id ?? "");
    }
  }, [activePage, setActivePage]);

  useEffect(() => {
    void reloadPages();
  }, [reloadPages]);

  const readerTabs = useMemo(
    () => [
      { id: "original" as const, label: t("tts.tabOriginal") },
      { id: "translation" as const, label: t("tts.tabTranslation") },
      { id: "summary" as const, label: t("tts.tabSummary") },
    ],
    [t],
  );
  // lva#365 P1: Ordnerleiste (Alle, Buch-Ordner, Texte) über der Seitenliste.
  const readerFolders = useReaderFolders(pages, activePage, sectionActive);
  // Seiten einem Projekt zuordnen oder daraus nehmen (Rechtsklick auf die
  // Seite), wie Besprechungen in „Gespräche“.
  const pageProjectMenu = useCallback(
    (page: PageInfo): ContextMenuItem[] => {
      const run = async (job: () => Promise<unknown>) => {
        try {
          await job();
          meldeProjekte("projekte");
        } catch (e) {
          toast.error(fehlerText(e, t));
        }
      };
      const inProject = (id: string) =>
        readerFolders.projectPages.get(id)?.has(page.id) ?? false;
      const items: ContextMenuItem[] = readerFolders.projekte
        .filter((p) => !inProject(p.id))
        .map((p, i) => ({
          id: `projekt-${p.id}`,
          label: t("tts.folders.addToProject", { name: p.title }),
          icon: FolderPlus,
          testId: "page-menu-project",
          separatorBefore: i === 0,
          onSelect: () =>
            void run(async () =>
              auspacken(await commands.projektSeiteZuordnen(p.id, page.id)),
            ),
        }));
      const current = projectIdOf(readerFolders.selection);
      const project = readerFolders.projekte.find((p) => p.id === current);
      if (project && inProject(project.id)) {
        items.push({
          id: "projekt-entfernen",
          label: t("tts.folders.removeFromProject", { name: project.title }),
          icon: FolderMinus,
          testId: "page-menu-project-remove",
          separatorBefore: items.length === 0,
          onSelect: () =>
            void run(async () =>
              auspacken(
                await commands.projektSeiteEntfernen(project.id, page.id),
              ),
            ),
        });
      }
      return items;
    },
    [
      readerFolders.projekte,
      readerFolders.projectPages,
      readerFolders.selection,
      t,
    ],
  );
  // Schmal (≤ 620 px): drei Ebenen Ordner → Liste → Reader (lva#365 P1b). Wer
  // Vorlesen wieder öffnet, landet im Reader, wo er aufgehört hat.
  const narrow = useSyncExternalStore(
    (cb) => {
      const mq = window.matchMedia("(max-width: 620px)");
      mq.addEventListener("change", cb);
      return () => mq.removeEventListener("change", cb);
    },
    () => window.matchMedia("(max-width: 620px)").matches,
    () => false,
  );
  const [mobileLevel, setMobileLevel] = useState<"folders" | "list" | "reader">(
    "reader",
  );
  useEffect(() => {
    if (sectionActive) setMobileLevel("reader");
  }, [sectionActive]);
  // Ebenenwechsel (≤ 620 px) blendet den fokussierten Bereich aus: den Fokus
  // auf den Anfang der neuen Ebene setzen, nicht auf <body> fallen lassen.
  const levelShown = useRef(mobileLevel);
  useEffect(() => {
    if (levelShown.current === mobileLevel) return;
    levelShown.current = mobileLevel;
    if (!narrow) return;
    const target =
      mobileLevel === "reader"
        ? '[data-testid="mback-reader"]'
        : mobileLevel === "list"
          ? '[data-testid="mback-list"]'
          : '[data-testid="reader-folders"] [data-folder][aria-current="true"], [data-testid="reader-folders"] [data-folder]';
    requestAnimationFrame(() =>
      document.querySelector<HTMLElement>(target)?.focus(),
    );
  }, [mobileLevel, narrow]);
  const folderEntry: FolderEntry | null =
    readerFolders.folders.books.find(
      (b) => bookFolderKey(b.bookId) === readerFolders.selection,
    ) ?? null;
  const folderPageIds = folderEntry?.pageIds ?? [];
  const pageIdSet = useMemo(() => new Set(pages.map((p) => p.id)), [pages]);
  const bookKiDocs = useBookKiDocs(
    folderPageIds,
    kiDocs.docs.map((d) => d.id).join("\n"),
  );

  /** Neue Seite mit Text anlegen und aktiv machen (Skript-Werkstatt). */
  const createPageWithText = useCallback(
    async (title: string, text: string): Promise<string | null> => {
      const created = await commands.pagesCreate(title);
      if (created.status !== "ok") return null;
      try {
        await store.save(
          created.data.id,
          JSON.stringify({ text, summary: "", sourceUrl: "", tab: "original" }),
        );
      } catch {
        return null;
      }
      await reloadPages();
      setActivePage(created.data.id);
      return created.data.id;
    },
    [reloadPages, setActivePage],
  );

  // Arbeitsstand der aktiven Seite laden. Die erste Seite uebernimmt
  // einmalig, was frueher app-weit im localStorage lag — sonst waere der
  // Text, der beim Update im Feld stand, kommentarlos weg.
  useEffect(() => {
    if (!activePage) return;
    pageLoaded.current = false;
    setGeladeneSeite(null);
    setLadeFehler(null);
    setLangCheckedFor(null);
    // Das Laden läuft über die Kette der Seitenzustände: es wartet auf alle
    // bereits eingereihten Schreibvorgänge dieser Seite (Rohfassung, Autosave der
    // eben verlassenen Seite) und sieht so den Stand danach, nie einen älteren.
    // Marke der Anzeige vor dem Lesen: hat danach ein Protokollschreiben die
    // Anzeige neu gesetzt, zeigt diese Antwort einen älteren Stand.
    // Ein überholter Ladevorgang (Seitenwechsel) setzt nichts mehr.
    let stale = false;
    void store.read(activePage).then((read) => {
      if (stale) return;
      // Lesefehler: nichts anzeigen, nichts speichern, sichtbar melden (lva#1250).
      if (read === null) {
        setLadeFehler(activePage);
        return;
      }
      const showFileLog = (entries: PasteLogEntry[]) => {
        if (!store.changedSince(activePage, read.mark)) publishLog(entries);
      };
      const data = read.text;
      if (data) {
        try {
          const state = JSON.parse(data) as {
            text?: string;
            summary?: string;
            kiDoc?: string | null;
            sourceUrl?: string;
            tab?: string;
            voices?: Record<string, string>;
            voicesChosen?: Record<string, true>;
            lang?: string;
            translatedLangs?: string[];
            autoTag?: AutoTagOptions;
            einfuegungen?: unknown;
          };
          setTranslatedLangs(
            Array.isArray(state.translatedLangs) ? state.translatedLangs : [],
          );
          // Die Anzeige kommt aus dem gelesenen Dateistand, außer ein
          // Protokollschreiben war inzwischen schneller (neuerer Stand).
          showFileLog(parsePasteLog(state.einfuegungen));
          setText(state.text ?? "");
          openModeRef.current?.(state.tab === "summary" ? "" : (state.text ?? ""));
          setAutoTagOptions(state.autoTag ?? null);
          setSummary("");
          setDocLoaded(null);
          setLegacySummary(
            state.summary?.trim()
              ? { page: activePage, text: state.summary }
              : null,
          );
          setOpenDocId(typeof state.kiDoc === "string" ? state.kiDoc : null);
          setSourceUrl(state.sourceUrl ?? "");
          setTabVoices(
            state.voices && typeof state.voices === "object"
              ? state.voices
              : {},
          );
          setVoicesChosen(
            state.voicesChosen && typeof state.voicesChosen === "object"
              ? state.voicesChosen
              : {},
          );
          setPageLang(typeof state.lang === "string" ? state.lang : null);
          // Läuft auf dieser Seite noch eine Sitzung (zurück aus einem anderen
          // App-Bereich), öffnet die Fassung, die gelesen wird.
          const reading =
            readerSession.active &&
            readerSession.lastPage === activePage &&
            readerSession.progress !== null &&
            (readerSession.tab === "translation" ||
              readerSession.tab === "summary")
              ? readerSession.tab
              : null;
          if (reading === "summary" && readerSession.docId)
            setOpenDocId(readerSession.docId);
          setTab(
            reading ??
              (state.tab === "translation" || state.tab === "summary"
                ? state.tab
                : "original"),
          );
        } catch {
          setText(data);
          openModeRef.current?.(data);
          showFileLog([]);
        }
      } else {
        // Einmalige Uebernahme der Werte aus der Zeit vor den Seiten — und
        // zwar wirklich EINmalig: die Schluessel werden nach dem Lesen
        // geloescht. Ohne das erbte jede neue, leere Seite denselben alten
        // Text, und "jede Seite hat ihren eigenen Inhalt" waere gelogen.
        const legacy = (key: string) => {
          const storageKey = `lva.ui.${key}`;
          const value = window.localStorage.getItem(storageKey) ?? "";
          window.localStorage.removeItem(storageKey);
          return value;
        };
        const legacyText = legacy("tts.text");
        setText(legacyText);
        openModeRef.current?.(legacyText);
        setSummary("");
        setDocLoaded(null);
        const legacySummaryText = legacy("tts.summary");
        setLegacySummary(
          legacySummaryText.trim()
            ? { page: activePage, text: legacySummaryText }
            : null,
        );
        setOpenDocId(null);
        setSourceUrl(legacy("tts.summary.url"));
        setTabVoices({});
        setVoicesChosen({});
        setPageLang(null);
        setTranslatedLangs([]);
        showFileLog([]);
        setTab("original");
      }
      setTranslation(null);
      textSeite.current = activePage;
      ladeNr.current += 1;
      // Vorschläge des Auto-Taggings gehören zum vorigen Stand (lva#1249).
      setTagSuggestions([]);
      setTagSuggestionsSourceText(null);
      pageLoaded.current = true;
      geladenRef.current = activePage;
      setGeladeneSeite(activePage);
      setPageLoadTick((n) => n + 1);
      // Ein Rettungsstand steht noch nicht in der Datei: Lade-Autosave jetzt
      // auslösen (auch wenn sich kein Wert gegenüber der vorigen Seite ändert),
      // der Snapshot im Store fällt erst nach dem gelungenen Schreiben weg.
      if (read.unsaved) {
        setRescueTick((n) => n + 1);
        toast.info(
          t("tts.pageRestoredUnsaved", {
            title:
              pagesRef.current.find((p) => p.id === activePage)?.title ??
              activePage,
          }),
          { id: `page-restored:${activePage}`, duration: 12000 },
        );
      }
    });
    return () => {
      stale = true;
    };
  }, [activePage, ladeVersuch]);

  // Ein anderes Geraet hat Seiten geschickt: Liste neu laden.
  useEffect(() => {
    const unlisten = listen("sync-changed", () => {
      void reloadPages();
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [reloadPages]);

  /** Arbeitsstand der Seite, wie er in state.json steht. */
  const pageStateJson = () =>
    JSON.stringify({
      text,
      // Bis zur Übernahme als KI-Dokument bleibt der alte Text stehen.
      summary: legacySummary?.page === activePage ? legacySummary.text : "",
      kiDoc: openDocId,
      sourceUrl,
      tab,
      voices: tabVoices,
      voicesChosen,
      lang: pageLang ?? undefined,
      translatedLangs,
      autoTag: autoTagOptions ?? undefined,
      // `einfuegungen` setzt der Store beim Schreiben aus der Datei ein.
    });

  /** Immer die Funktion des letzten Renders: ein wartender Schreibvorgang
   *  sichert so den aktuellen Text, nicht den vom Einfügen. */
  const pageStateJsonRef = useRef(pageStateJson);
  pageStateJsonRef.current = pageStateJson;

  /** Rohfassungen der Seite `page` ändern und sichern (`true`, wenn gesichert). */
  const writePasteLog = (
    page: string,
    change: (log: PasteLogEntry[]) => PasteLogEntry[],
  ): Promise<boolean> => store.commitLog(page, change);

  /** Seitenstand sichern; Fehler gehen an den Aufrufer (abhängige Aktionen brechen ab).
   *  Die eine Stelle für alle Aufrufer (lva#1250): Gesichert wird nur die Seite,
   *  deren Stand erfolgreich geladen ist und angezeigt wird. Lädt eine Seite noch
   *  oder ist sie nicht lesbar, gehört der angezeigte Zustand ihr nicht. */
  const savePageState = (page: string, json: string): Promise<void> =>
    page !== geladenRef.current
      ? Promise.reject(new Error(t("tts.pageLoadError")))
      : store.save(page, json);

  /**
   * Rohfassung einer Einfügung in state.json sichern, bevor der Editor den Text
   * bereinigt. `failed`, wenn das Schreiben scheitert, `full`, wenn die Grenze
   * erreicht ist (nichts wird verdrängt): der Editor fügt dann den Rohtext
   * unverändert ein. Das Prüfen auf Platz geschieht atomar mit dem Hinzufügen
   * in der Schreibkette der Datei. Wird mit der Seite des Einfügens aufgerufen,
   * auch wenn die Ansicht währenddessen wechselt.
   */
  const recordPaste = async (
    entry: PasteLogEntry,
  ): Promise<PasteRecordResult> => {
    if (!activePage) return "failed";
    const outcome = await store.addLogEntry(activePage, entry);
    if (outcome === "saved" || outcome === "full") return outcome;
    return "failed";
  };

  /** Ein Sichern des Seitenstands steht noch aus (siehe unten). */
  const savePending = useRef(false);
  // Arbeitsstand sichern — gebuendelt, eine halbe Sekunde nach der letzten
  // Aenderung. Jeder Tastendruck einzeln waere ein Schreibzugriff zu viel.
  /** Ausstehendes Sichern der zuletzt bearbeiteten Seite (innerhalb der halben Sekunde). */
  const pendingSave = useRef<{ page: string; run: () => void } | null>(null);
  useEffect(() => {
    // Seitenwechsel innerhalb der Wartezeit: der Stand der verlassenen Seite
    // (mit dem Text, der gerade eingefügt wurde) wird sofort gesichert, mit dem
    // Zustand DIESES Renders (also der alten Seite), statt zu verfallen.
    const pending = pendingSave.current;
    if (pending && pending.page !== activePage) {
      pendingSave.current = null;
      pending.run();
    }
    if (!activePage || !pageLoaded.current) return;
    savePending.current = true;
    const run = () => {
      pendingSave.current = null;
      void savePageState(activePage, pageStateJson())
        .finally(() => {
          if (activePage === activePageRef.current) savePending.current = false;
        })
        // Die Seitenliste zeigt Vorschau und Zeitpunkt — die stammen aus
        // genau dieser Datei und sollen nicht erst beim naechsten Start
        // stimmen. Und der Geraete-Sync soll die Aenderung zeitnah sehen.
        .then(
          () => {
            void reloadPages();
            void commands.syncTouch();
          },
          // Ein Hinweis, kein Stapel: derselbe ersetzt den vorigen. Eine
          // verlassene Seite wird genannt; ihr Stand bleibt im Store und wird
          // beim nächsten Öffnen der Seite erneut gesichert.
          (error: unknown) =>
            activePage === activePageRef.current
              ? toast.error(t("tts.pageSaveFailed"), {
                  id: "page-save-failed",
                })
              : toast.error(
                  // Die Zusage „wird erneut versucht“ nur, wenn der Store den
                  // Stand dieses Auftrags tatsächlich als Snapshot hält.
                  t(
                    error instanceof PageSaveError && error.kept
                      ? "tts.pageSaveFailedLeft"
                      : "tts.pageSaveFailedLost",
                    {
                      title:
                        pagesRef.current.find((p) => p.id === activePage)
                          ?.title ?? activePage,
                    },
                  ),
                  { id: `page-save-failed:${activePage}` },
                ),
        );
    };
    pendingSave.current = { page: activePage, run };
    const handle = window.setTimeout(run, 500);
    return () => window.clearTimeout(handle);
  }, [
    activePage,
    text,
    legacySummary,
    openDocId,
    sourceUrl,
    tab,
    tabVoices,
    voicesChosen,
    pageLang,
    translatedLangs,
    autoTagOptions,
    rescueTick,
  ]);

  // Sekundenzähler nur während des Serverstarts.
  useEffect(() => {
    if (status?.phase === "starting") {
      if (startingTimer.current === null) {
        setStartingSeconds(0);
        startingTimer.current = window.setInterval(
          () => setStartingSeconds((s) => s + 1),
          1000,
        );
      }
    } else if (startingTimer.current !== null) {
      window.clearInterval(startingTimer.current);
      startingTimer.current = null;
      setStartingSeconds(0);
    }
    return () => {
      if (startingTimer.current !== null) {
        window.clearInterval(startingTimer.current);
        startingTimer.current = null;
      }
    };
  }, [status?.phase]);

  const phase = status?.phase ?? "stopped";
  const speaking = phase === "speaking";
  const playbackSpeed = getSetting("tts_speed") ?? 1.0;
  // Tempowechsel mitten im Satz: das Gespielte mit dem alten Tempo
  // festhalten, sonst springt die Markierung vor oder zurück. Vor dem
  // Zeichnen, damit kein Bild mit dem Sprung entsteht.
  const speedRef = useRef(playbackSpeed);
  useLayoutEffect(() => {
    const old = speedRef.current;
    speedRef.current = playbackSpeed;
    if (old === playbackSpeed) return;
    const now = performance.now();
    setSentenceStart((prev) =>
      prev && prev.ms > 0 ? retimeClock(prev, now, old) : prev,
    );
  }, [playbackSpeed]);
  const sentenceClock = useMemo<SentenceClock | null>(
    () =>
      speaking && sentenceStart && sentenceStart.ms > 0
        ? { ...sentenceStart, speed: playbackSpeed }
        : null,
    [speaking, sentenceStart, playbackSpeed],
  );
  const starting = phase === "starting";

  /**
   * Sprechbindung (lva#1256, Codex Auflage 5): Reiter, Seite, Original,
   * Sprache, Freigabe und Text beim Start. Nach jedem `await` und nach jedem
   * Dialog wird sie erneut geprüft, bevor der Kern etwas bekommt.
   */
  type Sprechbindung = {
    tab: string;
    stand: Ladestand;
    original: string;
    lang: string;
    gen: number;
    text: string;
  };
  const sprechbarJetzt = () =>
    !seiteGesperrtRef.current &&
    (tabRef.current !== "translation" || feldBereitJetzt());
  const sprechBindung = (): Sprechbindung => ({
    tab: tabRef.current,
    stand: ladestand(),
    original: textRef.current,
    lang: targetLangRef.current,
    gen: automatRef.current.gen,
    text: spokenText,
  });
  const bindungGilt = (b: Sprechbindung | null) =>
    !!b &&
    tabRef.current === b.tab &&
    giltNoch(b.stand) &&
    textRef.current === b.original &&
    (b.tab !== "translation" ||
      (targetLangRef.current === b.lang &&
        feldBereitJetzt(b.gen) &&
        translationRef.current === b.text));
  /** Bindung der laufenden Sprechsitzung: Fortsetzen und Sprünge nur in ihr. */
  const sitzungBindung = sitzungBindungRef;
  bindungGiltRef.current = bindungGilt;

  const speak = async () => {
    // Seite lädt noch oder ist nicht lesbar: nichts vorlesen (lva#1250);
    // die Übersetzung nur freigegeben (lva#1256).
    if (!sprechbarJetzt()) return;
    // Fortgesetzt wird nur die Sitzung DESSELBEN Reiters. Ohne diese
    // Pruefung galt nach einer Pause im Original "Fortsetzen moeglich" —
    // und Play auf dem Uebersetzungs-Reiter setzte die alte Sitzung fort,
    // las also das Original, obwohl die Uebersetzung offen war.
    if (canResume && sessionHere()) {
      await resumeSpeaking();
      return;
    }
    // Skript-Pruefung: ein Befund blockiert nicht, fragt aber nach -- nur
    // beim Start, nicht beim Fortsetzen derselben Sitzung. Frisch geprueft,
    // nicht aus der verzoegerten Liste: wer direkt nach dem Tippen auf Play
    // drueckt, soll nicht durch das Debounce-Fenster rutschen.
    if (freshFindings().length > 0) {
      setCheckDialog("speak");
      return;
    }
    await speakNow();
  };

  /** Ab dem Satz an der Rechtsklick-Stelle vorlesen -- oder nur diesen. */
  const speakFrom = async (charOffset: number, onlyOne: boolean) => {
    // Seite lädt noch oder ist nicht lesbar: nichts vorlesen (lva#1250);
    // die Übersetzung nur freigegeben (lva#1256).
    if (!sprechbarJetzt()) return;
    const bindung = sprechBindung();
    // Jede neue Lesestelle verwirft den Absatz-Merker; ein Absatzsprung setzt
    // ihn direkt nach diesem Aufruf wieder (lva#781, Codex-Review #793).
    paragraphPendingRef.current = null;
    setLastError(null);
    setSpeakProgress(null);
    setCurrentIndex(null);
    setTruncated(null);
    sessionTab.current = tab;
    sessionDocId.current = tab === "summary" ? openDocIdRef.current : null;
    // Die Engine bekommt den Text ohne Markdown (lva#148); der Offset wandert
    // mit — ebenso beim Umschreiben der Tags in die englische Form.
    const script = toSpokenScript(spokenText);
    // Offset über eine Marke im ganzen Text abbilden statt über den
    // abgeschnittenen Anfang: ein Schnitt in *kursiv* oder einer Überschrift
    // verschöbe sonst die Stelle um ein Zeichen.
    const MARK = "\uE000";
    const scriptOffset =
      script === spokenText
        ? charOffset
        : Math.max(
            0,
            toSpokenScript(
              spokenText.slice(0, charOffset) + MARK + spokenText.slice(charOffset),
            ).indexOf(MARK),
          );
    locatorRef.current?.reset(charOffset);
    lastLocated.current = null;
    readerSession.active = true;
    readerSession.rangeStart = charOffset;
    // „Nur diesen Satz“ verschiebt die gemerkte Stelle nicht.
    sessionResumeKey.current = onlyOne ? null : resumeKeyRef.current;
    startReaderReading(
      voiceOwner && !voiceOwner.startsWith("page_") ? voiceOwner : null,
      `${activePage}:${tab}:${contentLang ?? "original"}:${openDocIdRef.current ?? ""}`,
      kurzbuch ? "kurzbuch" : "audio", readerBlocks, charOffset,
    );
    const canon = canonicalizeTagsAt(script, scriptOffset);
    // „Nur diesen Satz“ liest nie im nächsten Teil weiter.
    if (onlyOne) partSession.current = null;
    const session = onlyOne ? null : startPartSession();
    const token = ++speakToken.current;
    // Lexikon-Kontext (Buch/Seite) muss stehen, bevor synthetisiert wird (lva#943).
    const kontextOk = await lexikonKontextAbwarten();
    // Während des Wartens gestoppt oder neu gestartet: dieser Start entfällt.
    if (speakToken.current !== token) return;
    // Inzwischen anderes Feld, andere Freigabe oder anderer Text (lva#1256).
    if (kontextOk && !bindungGilt(bindung)) {
      endPartSession(session);
      return;
    }
    sitzungBindung.current = bindung;
    const result = !kontextOk
      ? lexikonKontextFehler()
      : await commands.ttsSpeakTextFrom(
      canon.text,
      canon.offset,
      onlyOne,
    );
    if (result.status === "error") {
      endPartSession(session);
      setLastError(result.error);
    } else {
      if (onlyOne && readerOrigin) publishReaderEnded();
      continueWithNextPart(session);
    }
  };
  speakFromRef.current = speakFrom;

  // Den Teilstand einer laufenden Übersetzung liest niemand vor (lva#1256,
  // Codex): er kann einer gespeicherten Korrektur widersprechen.

  // Vorab-Erzeugung: geaenderte Saetze in den Cache, ohne Wiedergabe.
  // Laeuft auch waehrend des Vorlesens; danach kann der Server weg.
  const [prewarm, setPrewarm] = useState<{
    done: number;
    total: number;
  } | null>(null);
  useEffect(() => {
    const un = listen<{ done: number; total: number; cancelled: boolean }>(
      "tts-prewarm-progress",
      (e) => {
        const { done, total, cancelled } = e.payload;
        if (cancelled || done >= total) {
          setPrewarm(null);
          if (!cancelled && total > 0) {
            toast.success(t("tts.prewarm.done", { count: total }));
          } else if (!cancelled) {
            toast.info(t("tts.prewarm.nothing"));
          }
          return;
        }
        setPrewarm({ done, total });
      },
    );
    return () => {
      un.then((f) => f());
    };
  }, [t]);
  const startPrewarm = async () => {
    if (!sprechbarJetzt()) return;
    const bindung = sprechBindung();
    setLastError(null);
    setPrewarm({ done: 0, total: 0 });
    // Lexikon-Kontext (Buch/Seite) muss stehen, bevor synthetisiert wird (lva#943).
    const kontextOk = await lexikonKontextAbwarten();
    if (kontextOk && !bindungGilt(bindung)) {
      setPrewarm(null);
      return;
    }
    const result = !kontextOk
      ? lexikonKontextFehler()
      : await commands.ttsPrewarm(
      canonicalizeTags(toSpokenScript(spokenText)),
    );
    if (result.status === "error") {
      setPrewarm(null);
      setLastError(result.error);
    }
  };

  const speakNow = async () => {
    // Seite lädt noch oder ist nicht lesbar: nichts vorlesen (lva#1250);
    // die Übersetzung nur freigegeben (lva#1256).
    if (!sprechbarJetzt()) return;
    const bindung = sprechBindung();
    // Weiterlesen ab der gemerkten Stelle dieser Seite (lva#148).
    const fallback = startNow();
    const resumeOffset =
      loadResumePoint(resumeKeyRef.current, spokenText) ??
      (fallback > 0 ? fallback : null);
    if (resumeOffset !== null) {
      setFollow(true);
      await speakFrom(resumeOffset, false);
      return;
    }
    setLastError(null);
    setFollow(true);
    setSpeakProgress(null);
    setCurrentIndex(null);
    setTruncated(null);
    sessionTab.current = tab;
    sessionDocId.current = tab === "summary" ? openDocIdRef.current : null;
    locatorRef.current?.reset(0);
    lastLocated.current = null;
    readerSession.active = true;
    readerSession.rangeStart = null;
    sessionResumeKey.current = resumeKeyRef.current;
    startReaderReading(
      voiceOwner && !voiceOwner.startsWith("page_") ? voiceOwner : null,
      `${activePage}:${tab}:${contentLang ?? "original"}:${openDocIdRef.current ?? ""}`,
      kurzbuch ? "kurzbuch" : "audio", readerBlocks, 0,
    );
    const session = startPartSession();
    const token = ++speakToken.current;
    // Lexikon-Kontext (Buch/Seite) muss stehen, bevor synthetisiert wird (lva#943).
    const kontextOk = await lexikonKontextAbwarten();
    // Während des Wartens gestoppt oder neu gestartet: dieser Start entfällt.
    if (speakToken.current !== token) return;
    if (kontextOk && !bindungGilt(bindung)) {
      endPartSession(session);
      return;
    }
    sitzungBindung.current = bindung;
    const result = !kontextOk
      ? lexikonKontextFehler()
      : await commands.ttsSpeakText(
      canonicalizeTags(toSpokenScript(spokenText)),
    );
    if (result.status === "error") {
      endPartSession(session);
      setLastError(result.error);
    } else {
      continueWithNextPart(session);
    }
  };

  /**
   * Stops playback outright — this is a cancel, not a suspend; "Fortsetzen"
   * restarts from the last fully spoken sentence.
   *
   * Deliberately NEVER disabled. It used to be gated on `speaking`, which is
   * derived from a phase event — and any event that put the phase back to
   * "ready" mid-playback (a server health check did exactly that) left the
   * only stop control greyed out while audio kept running. Cancelling when
   * nothing is playing costs nothing; being unable to cancel costs the user
   * their loudspeakers.
   */
  /** Pause: anhalten, Position behalten — Play setzt genau dort fort. */
  const pauseSpeaking = () => {
    speakToken.current += 1;
    setWaitingForTranslation(false);
    void commands.ttsCancel();
  };

  /**
   * Stop: anhalten UND an den Anfang. Das ist der Unterschied zu Pause und der
   * einzige Grund, warum das Design-System beide nebeneinander erlaubt —
   * decken sie sich, gehoert Stopp weg.
   */
  const stopSpeaking = () => {
    if (readerOrigin && readerSession.active) publishReaderEnded();
    speakToken.current += 1;
    setWaitingForTranslation(false);
    void commands.ttsCancel();
    partSession.current = null;
    lastSessionPage.current = null;
    endReaderSession();
    autoplayPage.current = null;
    setSpeakProgress(null);
    setCurrentIndex(null);
    // Stopp gilt der Sitzung, nicht der gerade offenen Seite. Eine
    // Begriffserklärung (lva#185) hat keine gemerkte Stelle: die des Buchs
    // bleibt stehen.
    if (sessionTab.current === "term") return;
    forgetResumePoint(sessionResumeKey.current ?? resumeKeyRef.current);
  };

  const resumeSpeaking = async () => {
    // Eine Übersetzungssitzung setzt nur in ihrer Bindung fort (lva#1256).
    if (
      sessionTab.current === "translation" &&
      !bindungGilt(sitzungBindung.current)
    )
      return;
    setLastError(null);
    // Nach einer Pause setzt Play die Sitzung derselben Seite fort — dann
    // gilt auch das Weiterlesen im nächsten Buchteil wieder.
    const session = startPartSession(lastSessionPage.current);
    speakToken.current += 1;
    const result = await commands.ttsSpeakResume();
    if (result.status === "error") {
      endPartSession(session);
      setLastError(result.error);
    } else continueWithNextPart(session);
  };

  /**
   * The whole text — speaker changes and all — written to one WAV instead of
   * only played. Goes through the same segmentation as playback, so the file
   * sounds like what you heard.
   */
  /**
   * Dateiname des naechsten Exports: `<Stimme>[-Zusatz]_<Zeitstempel>.<ext>`.
   * Nicht der Seitentitel — der ist lang und verdraengt in der Dateileiste
   * den Zeitstempel; die Seite kennt man ohnehin am Projektordner. Die
   * Namensbildung selbst steht in `exportName.ts`, ohne Oberflaeche pruefbar.
   */
  const nextExportName = (ext: string) => {
    let voice: string;
    if (scriptMode) {
      voice = t("tts.export.scriptStem");
    } else if (voiceValue.startsWith("provider:")) {
      // "Phonon · Nele": nur der Name der Stimme gehoert in den Dateinamen.
      const label =
        voiceOptions.find((option) => option.value === voiceValue)?.label ?? "";
      voice = label.split(" · ").slice(1).join(" ") || label;
    } else if (voiceValue.startsWith("piper:")) {
      const piper = piperVoices.find((v) => `piper:${v.id}` === voiceValue);
      // Nur der Name: Sprache und Qualitaet der Auswahl-Beschriftung gehoeren
      // nicht in einen Dateinamen.
      voice = piper ? piperVoiceLabel(piper).split(" · ")[0] : "";
    } else {
      voice =
        fishSpeakers.find((sp) => sp.id === voiceValue)?.displayName ?? "";
    }
    const suffix =
      tab === "translation"
        ? targetLangCode(targetLang).toUpperCase()
        : tab === "summary"
          ? t("tts.export.summaryStem")
          : "";
    return audioExportName({
      voice,
      suffix,
      fallback: t("tts.export.untitled"),
      ext,
    });
  };

  const saveSpokenAudio = async () => {
    // Nur ein freigegebenes Feld wird vertont (lva#1256): sonst schriebe der
    // Export fremden Text unter dem Kürzel der gewählten Sprache.
    if (!sprechbarJetzt()) return;
    if (freshFindings().length > 0) {
      setCheckDialog("save");
      return;
    }
    await saveSpokenAudioNow();
  };

  const saveSpokenAudioNow = async () => {
    if (!sprechbarJetzt()) return;
    const bindung = sprechBindung();
    setLastError(null);
    // Der Speichern-Dialog schlaegt den Projektordner der Seite vor: dort
    // sammelt die Dateileiste rechts, was zu diesem Arbeitsblatt gehoert.
    // Ein anderer Ort bleibt jederzeit waehlbar.
    // Das Format steht in den Einstellungen — der Dialog fragt es nicht noch
    // einmal. Wer einmal MP3 gewaehlt hat, bekommt MP3 vorgeschlagen.
    // "opus" schlaegt bewusst eine .wav vor: einen Opus-Kodierer gibt es
    // nicht, der Export schreibt dafuer WAV-Daten — eine Datei namens .opus
    // mit WAV-Inhalt waere eine Luege ueber ihren eigenen Inhalt.
    const format = (getSetting("tts_export_format") ?? "wav").toLowerCase();
    const ext = format === "mp3" ? "mp3" : "wav";
    const filterName = ext === "mp3" ? "MP3" : "WAV";
    let defaultPath = nextExportName(ext);
    if (activePage) {
      const dir = await commands.pageDir(activePage);
      if (dir.status === "ok") {
        defaultPath = `${dir.data}\\${nextExportName(ext)}`;
      }
    }
    const target = await save({
      filters: [{ name: filterName, extensions: [ext] }],
      defaultPath,
    });
    if (typeof target !== "string") return;
    // Während des Dialogs gewechselt oder neu übersetzt: nichts schreiben.
    if (!bindungGilt(bindung)) {
      toast(t("tts.pageChangedMeanwhile"));
      return;
    }
    setSaving(true);
    setExportProgress({ position: 0, total: 0 });
    setExportEta(null);
    exportPerSentence.current = null;
    exportTick.current = { time: performance.now(), position: 0 };
    // Returns at once; the run reports itself through tts-export-progress.
    // Lexikon-Kontext (Buch/Seite) muss stehen, bevor synthetisiert wird (lva#943).
    const kontextOk = await lexikonKontextAbwarten();
    if (kontextOk && !bindungGilt(bindung)) {
      setSaving(false);
      setExportProgress(null);
      exportTick.current = null;
      toast(t("tts.pageChangedMeanwhile"));
      return;
    }
    const result = !kontextOk
      ? lexikonKontextFehler()
      : await commands.ttsSpeakToFile(
      canonicalizeTags(toSpokenScript(spokenText)),
      target,
    );
    if (result.status === "error") {
      setSaving(false);
      setExportProgress(null);
      setExportEta(null);
      exportTick.current = null;
      setLastError(result.error);
      return;
    }
    // Der Befehl liefert den Pfad, der wirklich entsteht — bei MP3 mit
    // korrigierter Endung.
    exportPath.current = result.data;
  };

  const cancelExport = () => {
    void commands.ttsExportCancel();
  };

  /** One sentence back or forward — the unit spoken text moves in. */
  const seekSentence = (delta: number) => {
    // Springen bewegt die laufende Sitzung — auf einem anderen Reiter gibt
    // es nichts, worin man springen koennte.
    if (!sessionHere()) return;
    void commands.ttsSpeakSeek(delta);
  };

  // Waehrend des Serverstarts gibt es nichts fortzusetzen: der Lauf haengt noch im Start,
  // auch wenn sein Zaehler (`tts-speak-progress` zu Beginn) schon steht.
  const canResume =
    !speaking &&
    !starting &&
    speakProgress !== null &&
    speakProgress.position < speakProgress.total;
  // Zaehler "Satz n/m": der Satz, der zu hoeren ist (1-basiert) -- steht ab dem Start, nicht erst
  // nach dem ersten fertigen Satz.
  const sentenceCounter =
    speakProgress !== null
      ? (() => {
          const shown = shownSentenceNumber(
            currentIndex ?? speakProgress.position,
            speakProgress.total,
          );
          return shown === null
            ? null
            : { position: shown, total: speakProgress.total };
        })()
      : null;

  // Stimmenliste, Piper-Stimmen, Fish-Zustand und Stimmenwechsel kommen aus dem
  // Baustein, den auch die Wiedergabeleiste der Aufnahmen nutzt.
  const {
    fishReady,
    speakers: fishSpeakers,
    piperVoices,
    providerEngineId,
    providerLabel,
    voiceValue,
    scriptMode,
    applyVoiceValue,
    fishKnown,
    selectedVoiceNotSetUp,
    noVoiceSetUp,
    piperVoiceLabel,
    options: voiceOptions,
    sampleOf,
    tryOf,
    languageOf: voiceLanguageOf,
    bestVoiceFor,
    phononOf,
    valueOfPref,
  } = useVoiceChoice(phase);

  // Die Stimme gehoert zum Reiter -- bei der Uebersetzung zur Sprache: Englisch
  // liest Lessac, Franzoesisch eine andere, ohne neu zu waehlen.
  // KI-Dokumente (lva#217): die Stimme gehört zur Sprache des offenen
  // Dokuments, damit ein deutsches und ein englisches Kurzbuch desselben
  // Buchs je ihre passende Stimme behalten.
  const docLang = useMemo(() => {
    if (tab !== "summary" || !openDocId) return null;
    const stored = kiDocs.docs.find((d) => d.id === openDocId)?.language;
    return stored || detectLanguage(summary);
  }, [tab, openDocId, kiDocs.docs, summary]);
  const voiceKey =
    tab === "translation"
      ? `translation:${targetLang}`
      : tab === "summary" && docLang
        ? `summary:${docLang}`
        : tab;
  /** Sprache dessen, was der offene Reiter vorliest. */
  const contentLang = useMemo(() => {
    if (tab === "translation") return targetLangCode(targetLang);
    if (tab === "summary") return docLang ?? detectLanguage(summary);
    return pageLang;
  }, [tab, targetLang, docLang, pageLang]);
  // Stimme je Buchsprache (lva#352): wem die Seite gehört (Buch der
  // Bibliothek, sonst die Seite selbst) und was dafür gemerkt ist.
  // Erst nach der Suche in der Bibliothek steht fest, ob die Seite einem Buch
  // gehört; bis dahin wird weder gemerkt noch angewendet (sonst landete eine
  // frühe Wahl unter der Seite statt unter dem Buch).
  const [pageOwner, setPageOwner] = useState<{
    page: string;
    owner: string;
  } | null>(null);
  useEffect(() => {
    const page = activePage;
    if (!page) return;
    let cancelled = false;
    const done = (bookId: string | null | undefined) => {
      if (!cancelled) setPageOwner({ page, owner: bookId || `page_${page}` });
    };
    void commands
      .libraryList()
      .then((r) =>
        done(
          r.status === "ok"
            ? r.data.find((b) => b.text?.page_id === page || b.editions?.some((e) => e.text?.page_id === page))?.id
            : null,
        ),
      )
      .catch(() => done(null));
    return () => {
      cancelled = true;
    };
  }, [activePage]);
  const voiceOwner =
    pageOwner && pageOwner.page === activePage ? pageOwner.owner : null;
  // Aussprache-Lexikon (lva#943): welches Buch bzw. welche Seite gerade vorgelesen wird.
  // Das Backend rät nichts aus dem Text; ohne Kontext gilt nur das globale Lexikon.
  const lexikonBuch =
    voiceOwner && !voiceOwner.startsWith("page_") ? voiceOwner : null;
  const lexikonBereit = !activePage || voiceOwner !== null;
  // Vorlesen, Vorpuffern und Export warten auf den gesetzten Kontext. Steht die
  // Zugehörigkeit zum Buch noch aus, hängt ein offenes Versprechen daran, das der
  // spätere Aufruf erfüllt; eine Obergrenze verhindert, dass Vorlesen je hängt.
  const lexikonKontext = useRef<{
    promise: Promise<boolean>;
    aufloesen?: (p: Promise<boolean>) => void;
  }>({ promise: Promise.resolve(true) });
  // Generation des Kontexts: jeder Lauf des Effekts zählt hoch (lva#992).
  const lexikonGen = useRef(0);
  // Generation, deren Kontext der Kern zuletzt bestätigt hat und die danach durch
  // keinen anderen Aufruf (etwa den Rückfall) wieder abgelöst wurde.
  const lexikonGesetzt = useRef(-1);
  // Stand beim letzten Lauf des Effekts: stand der Buchbezug schon fest?
  const lexikonBereitNun = useRef(false);
  // Jeder Aufruf trägt beim Senden eine fortlaufende Nummer; der Kern verwirft einen
  // Aufruf, der nach einem neueren eintrifft. So kann ein hängender alter Aufruf den
  // neuen nie überschreiben, auch nicht nach Ablauf eines Zeitlimits.
  const lexikonSenden = (kontext: LexikonKontextWahl) => {
    const epoche = naechsteLexikonEpoche();
    const antwort = ladeLexikonSitzung().then((sitzung) =>
      commands.lexikonKontext({
        ...kontext,
        sitzung,
        epoche,
      }),
    );
    return { antwort, epoche };
  };
  useEffect(() => {
    const gen = ++lexikonGen.current;
    lexikonBereitNun.current = lexikonBereit;
    if (!lexikonBereit) {
      if (!lexikonKontext.current.aufloesen) {
        let aufloesen: (p: Promise<boolean>) => void = () => {};
        const promise = new Promise<boolean>((r) => {
          aufloesen = (p) => r(p);
        });
        lexikonKontext.current = { promise, aufloesen };
      }
      return;
    }
    const { antwort, epoche } = lexikonSenden({
      buch_id: lexikonBuch,
      seite_id: activePage || null,
    });
    const p = antwort
      .then((r) => {
        if (r.status !== "ok") throw new Error(r.error);
        // Nur bestätigen, wenn weder ein neuerer Kontext noch der Rückfall folgte.
        if (gen === lexikonGen.current && epoche === lexikonEpoche)
          lexikonGesetzt.current = gen;
        return true;
      })
      .catch((e: unknown) => {
        if (gen === lexikonGen.current)
          toast.error(t("tts.lexikon.kontextFehler"), {
            description: e instanceof Error ? e.message : String(e),
          });
        return false;
      });
    const offen = lexikonKontext.current.aufloesen;
    lexikonKontext.current = { promise: p };
    offen?.(p);
  }, [lexikonBereit, lexikonBuch, activePage, t]);
  // Darf synthetisiert werden? Nur, wenn der Kern den Kontext der aktuellen Generation
  // bestätigt hat. Ist er nach 3 s nicht gesetzt oder schlug er fehl, wird er auf
  // „nur global“ zurückgesetzt, damit nie die Regeln eines anderen Buchs gelten.
  // Gelingt auch das nicht (oder nicht binnen 3 s), oder wechselt der Kontext
  // währenddessen, startet nichts (Codex #990, lva#992).
  const lexikonKontextAbwarten = async (): Promise<boolean> => {
    const frist = Date.now() + LEXIKON_ZEITLIMIT_MS;
    // Der Auftrag gehört zur Seite, die beim Start offen war: Wechselt sie
    // währenddessen, startet nichts (der Text stammt von der alten Seite). Stand
    // der Kontext schon fest, gilt auch jeder Wechsel des Kontexts als überholt;
    // steht erst der Buchbezug derselben Seite aus, darf er das Warten beenden.
    const seite0 = activePageRef.current;
    const gen0 = lexikonGen.current;
    const strikt = lexikonBereitNun.current;
    let ergebnis: boolean | "zeit" = "zeit";
    let zuletzt: Promise<boolean> | null = null;
    for (;;) {
      const promise = lexikonKontext.current.promise;
      // Dasselbe Versprechen noch einmal abzuwarten brächte nichts Neues.
      if (promise === zuletzt) break;
      zuletzt = promise;
      ergebnis = await Promise.race([
        promise,
        new Promise<"zeit">((r) =>
          setTimeout(() => r("zeit"), Math.max(0, frist - Date.now())),
        ),
      ]);
      // Ein inzwischen überholter Kontext zählt nicht: auf den neuen warten.
      if (
        ergebnis === true &&
        lexikonGesetzt.current !== lexikonGen.current &&
        Date.now() < frist
      )
        continue;
      break;
    }
    if (activePageRef.current !== seite0) return false;
    if (strikt && gen0 !== lexikonGen.current) return false;
    if (ergebnis === true && lexikonGesetzt.current === lexikonGen.current)
      return true;
    const gen = lexikonGen.current;
    const rueckfall = await Promise.race([
      lexikonSenden({ buch_id: null, seite_id: null }).antwort,
      new Promise<null>((r) =>
        setTimeout(() => r(null), LEXIKON_ZEITLIMIT_MS),
      ),
    ]).catch(() => null);
    if (
      !rueckfall ||
      rueckfall.status !== "ok" ||
      gen !== lexikonGen.current ||
      activePageRef.current !== seite0
    )
      return false;
    if (ergebnis === "zeit") toast(t("tts.lexikon.kontextZeit"));
    return true;
  };
  const lexikonKontextFehler = () => ({
    status: "error" as const,
    error: t("tts.lexikon.kontextGesperrt"),
  });
  const [lexikonOffen, setLexikonOffen] = useState(false);
  const [lexikonStartWort, setLexikonStartWort] = useState("");
  const lexikonOeffnen = () => {
    setLexikonStartWort(wortAusMarkierung(window.getSelection()?.toString()));
    setLexikonOffen(true);
  };
  const prefLang = voiceOwner ? prefLanguage(contentLang) : null;
  const [prefsTick, setPrefsTick] = useState(0);
  useEffect(() => {
    const bump = () => setPrefsTick((n) => n + 1);
    // Nicht `CHANGED_EVENT`: das feuert bei jedem gesicherten Lesestand.
    const events = [VOICE_PREFS_EVENT, PROGRESS_HYDRATED];
    for (const e of events) window.addEventListener(e, bump);
    return () => {
      for (const e of events) window.removeEventListener(e, bump);
    };
  }, []);
  const resolvedPref = useMemo(
    () => resolveVoicePref(voiceOwner, prefLang, valueOfPref),
    // prefsTick: Änderung im Speicher (eigene Wahl, Abgleich, Start).
    [voiceOwner, prefLang, valueOfPref, prefsTick],
  );
  // Gleiches Ergebnis, gleiches Objekt: die Effekte unten laufen nur bei
  // einer echten Änderung.
  const prefVoiceId = resolvedPref
    ? `${resolvedPref.source}|${resolvedPref.value}`
    : "";
  const prefVoice = useMemo(
    () => resolvedPref,
    [prefVoiceId],
  );
  /** Wahl dieses Reiters merken: für die Sprache oder, hat das Buch eine
      eigene Stimme, nur für das Buch. */
  const rememberVoice = (value: string) => {
    if (!prefLang || !value || value === VOICE_MANAGE) return;
    const key =
      voiceOwner && hasBookPref(voiceOwner, prefLang)
        ? bookVoiceKey(voiceOwner, prefLang)
        : langVoiceKey(prefLang);
    writeDesktopPref(key, value, phononOf(value));
  };
  /** „Nur für dieses Buch“ ein- oder ausschalten. */
  const setBookOnly = (on: boolean) => {
    if (!voiceOwner || !prefLang) return;
    const key = bookVoiceKey(voiceOwner, prefLang);
    if (!on) {
      clearPref(key);
      return;
    }
    if (voiceValue && voiceValue !== VOICE_MANAGE)
      writeDesktopPref(key, voiceValue, phononOf(voiceValue));
  };
  const bookOnly = prefsTick >= 0 && hasBookPref(voiceOwner, prefLang);
  // Seiten- oder Reiterwechsel (die Seite laedt `tabVoices` und `tab` aus ihrem
  // Zustand): die fuer diese Seite und diesen Reiter gemerkte Stimme wird aktiv.
  // Vorrang hat die Stimme des Buchs bzw. der Sprache (lva#352); erst mit
  // erkannter Sprache, sonst schaltete eine noch alte Sprache kurz um.
  // Je (Seite, Reiter, Stimme) genau einmal: ein Neuaufbau von `applyVoiceValue`
  // (Einstellungen neu geladen) wiederholt eine fehlgeschlagene Wahl nicht.
  const appliedFor = useRef<string | null>(null);
  /** Die ausstehende Wahl dieses Effekts: wem sie gehoert, wenn `voiceValue` sie meldet. */
  const pendingApply = useRef<{
    value: string;
    page: string | null;
    key: string;
  } | null>(null);
  const langReady =
    tab !== "original" || langCheckedFor === (activePage ?? null);
  useEffect(() => {
    const wanted =
      (langReady ? prefVoice?.value : undefined) ??
      tabVoices[voiceKey] ??
      (tab === "translation" ? tabVoices.translation : undefined);
    if (!wanted) return;
    const marker = `${activePage ?? ""}|${voiceKey}|${wanted}|${fishReady}`;
    // Schon aktiv (z. B. gerade im Dropdown gewaehlt): als erledigt merken, damit
    // ein spaeteres Zurueckschalten auf diese Wahl nicht an einer alten Marke haengt.
    // Vor der Fish-Sperre: sonst bliebe bei unbekanntem Fish-Stand die Marke des
    // vorigen Reiters stehen, und der Rückweg dorthin griffe nicht (lva#1259).
    if (wanted === voiceValue) {
      appliedFor.current = marker;
      return;
    }
    // Erst mit bekanntem Fish-Stand; ändert er sich, darf die Wahl neu greifen
    // (eine gemerkte Fish-Stimme kommt zurück, sobald Fish lauffähig ist).
    const isFishValue =
      !wanted.startsWith("piper:") && !wanted.startsWith("provider:");
    if (isFishValue && !fishKnown) return;
    if (appliedFor.current === marker) return;
    appliedFor.current = marker;
    pendingApply.current = {
      value: wanted,
      page: activePage ?? null,
      key: voiceKey,
    };
    applyVoiceValue(wanted);
    // voiceValue absichtlich nicht in den Abhaengigkeiten: der Effekt soll
    // beim Umschalten greifen, nicht bei jeder Einstellungsaenderung.
  }, [
    tab,
    voiceKey,
    tabVoices,
    applyVoiceValue,
    activePage,
    fishKnown,
    fishReady,
    prefVoice,
    langReady,
  ]);
  // Jede Wahl (Dropdown, Wiedergabeleiste, Einstellungen) gilt fuer die
  // aktuelle Seite und den aktuellen Reiter: so kommt man beim Zurueckschalten
  // zu ihr zurueck. Meldet `voiceValue` die Wahl des Effekts oben (sie kommt
  // erst nach dem Neuladen der Einstellungen), gehoert sie dem Reiter, fuer den
  // sie angewendet wurde -- nicht dem, der inzwischen offen ist.
  useEffect(() => {
    if (!voiceValue || voiceValue === "@manage") return;
    const pending = pendingApply.current;
    let target = voiceKey;
    if (pending && pending.value === voiceValue) {
      pendingApply.current = null;
      if (pending.page !== (activePage ?? null)) return;
      target = pending.key;
    } else if (
      tabVoices[target] !== undefined &&
      tabVoices[target] !== voiceValue
    ) {
      // Ein Wechsel von außen (Einstellungen, Wiedergabeleiste der
      // Aufnahmen): gilt als Handwahl, die Buchsprache stellt sie nicht um.
      markVoiceChosen(target);
    }
    setTabVoices((current) =>
      current[target] === voiceValue
        ? current
        : { ...current, [target]: voiceValue },
    );
    // voiceKey absichtlich nicht: beim Reiterwechsel ist voiceValue noch die
    // Stimme des alten Reiters.
  }, [voiceValue]);

  // Buchsprache (Patrick 01.11.): beim Import und bei jeder größeren
  // Änderung aus dem Originaltext erkannt und im Arbeitsstand der Seite
  // gespeichert; steht die Seite in der Bibliothek, auch im Buch.
  // Text samt Seite und Ladezähler: nach einem Seitenwechsel gehört der
  // entprellte Text noch kurz zur alten Seite und wird dann übergangen.
  const langInput = useMemo(
    () => ({ text, page: activePage, tick: pageLoadTick }),
    [text, activePage, pageLoadTick],
  );
  const langSource = useDebouncedValue(langInput, 800);
  useEffect(() => {
    if (
      !pageLoaded.current ||
      langSource.page !== activePage ||
      langSource.tick !== pageLoadTick
    )
      return;
    const found = detectLanguage(langSource.text);
    setLangCheckedFor(activePage ?? null);
    if (!found || found === pageLang) return;
    setPageLang(found);
    const page = activePage;
    if (!page) return;
    void commands
      .libraryList()
      .then((r) => {
        if (r.status !== "ok") return;
        const book = r.data.find((b) => b.text?.page_id === page);
        // Nur ergänzen: eine vorhandene Sprache (Open Library, von Hand)
        // bleibt stehen.
        if (!book || book.language) return;
        void commands.librarySave({ ...book, language: found });
      })
      .catch(() => undefined);
    // pageLang absichtlich nicht: nur ein neuer Text löst die Erkennung aus.
  }, [langSource, activePage, pageLoadTick]);
  const markVoiceChosen = (key: string) =>
    setVoicesChosen((current) =>
      current[key] ? current : { ...current, [key]: true },
    );
  // Passt die Stimme des Reiters nicht zur Sprache und wurde sie nicht von
  // Hand gewählt, nimmt der Reiter die naheliegende passende Stimme
  // (englisches Buch -> englische Stimme; Übersetzung -> Zielsprache).
  const autoVoiceFor = useRef<string | null>(null);
  useEffect(() => {
    if (!pageLoaded.current || !contentLang || voicesChosen[voiceKey]) return;
    // Gemerkte Stimme der Sprache oder des Buchs geht vor (lva#352).
    if (prefVoice) return;
    if (langCheckedFor !== (activePage ?? null)) return;
    const current = tabVoices[voiceKey] ?? voiceValue;
    if (!current || current === VOICE_MANAGE) return;
    const lang = voiceLanguageOf(current);
    // Nur zwischen Sprachen, die die Erkennung kennt: eine niederländische
    // Stimme bleibt, auch wenn der Text für Englisch gehalten würde.
    if (lang === null || lang === contentLang || !isKnownLanguage(lang)) return;
    const better = bestVoiceFor(contentLang, current);
    if (!better || better === current) return;
    const marker = `${activePage ?? ""}|${voiceKey}|${contentLang}|${current}`;
    if (autoVoiceFor.current === marker) return;
    autoVoiceFor.current = marker;
    setTabVoices((v) => ({ ...v, [voiceKey]: better }));
  }, [
    contentLang,
    voiceKey,
    tabVoices,
    voiceValue,
    voicesChosen,
    voiceLanguageOf,
    bestVoiceFor,
    activePage,
    pageLoadTick,
    langCheckedFor,
    prefVoice,
  ]);
  // Sprachfilter der Stimmenauswahl: „Passend“ zeigt die Stimmen der
  // Textsprache und die, die jede Sprache sprechen; die gewählte bleibt immer.
  const [voiceLangFilter, setVoiceLangFilter] = usePersistentState<string>(
    "tts.voices.langFilter",
    "auto",
    (v) => /^(auto|all|[a-z]{2,3})$/.test(v),
  );
  const voiceLangs = useMemo(() => {
    const set = new Set<string>();
    for (const o of voiceOptions) {
      const l = voiceLanguageOf(o.value);
      if (l) set.add(l);
    }
    return [...set].sort();
  }, [voiceOptions, voiceLanguageOf]);
  const langName = (code: string) => {
    try {
      return (
        new Intl.DisplayNames([i18n.language || "de"], { type: "language" }).of(
          code,
        ) ?? code
      );
    } catch {
      return code;
    }
  };
  const filterLang =
    voiceLangFilter === "auto"
      ? contentLang
      : voiceLangFilter === "all"
        ? null
        : voiceLangFilter;
  const shownVoiceOptions = filterLang
    ? voiceOptions.filter((o) => {
        if (o.value === voiceValue || o.value === VOICE_MANAGE) return true;
        const l = voiceLanguageOf(o.value);
        return l === null || l === filterLang;
      })
    : voiceOptions;
  const voiceFilterChips =
    voiceLangs.length > 1 || contentLang ? (
      <div
        role="group"
        aria-label={t("tts.voices.filter.label")}
        className="flex flex-wrap gap-1 border-b border-mid-gray/30 px-1 pt-0.5 pb-1.5"
        data-testid="voice-lang-filter"
      >
        {[
          ...(contentLang ? ["auto"] : []),
          "all",
          // Die Textsprache steckt schon in „Passend“.
          ...voiceLangs.filter((l) => l !== contentLang),
        ].map((key) => {
          const active =
            key === voiceLangFilter ||
            (key === "all" && voiceLangFilter === "auto" && !contentLang);
          return (
            <button
              key={key}
              type="button"
              aria-pressed={active}
              onClick={() => setVoiceLangFilter(key)}
              className={`cursor-pointer rounded-full border px-2 py-0.5 text-xs ${
                active
                  ? "border-logo-primary bg-logo-primary/15 font-medium text-text"
                  : "border-mid-gray/40 text-text/80 hover:bg-mid-gray/15"
              }`}
              data-testid={`voice-lang-filter-${key}`}
            >
              {key === "auto"
                ? t("tts.voices.filter.auto", {
                    language: langName(contentLang ?? ""),
                  })
                : key === "all"
                  ? t("tts.voices.filter.all")
                  : langName(key)}
            </button>
          );
        })}
      </div>
    ) : undefined;

  // Wofür die Wahl gilt (lva#352): für alle Bücher dieser Sprache oder nur
  // für dieses Buch. Ohne erkannte Sprache bleibt die Wahl wie bisher.
  const bookVoiceMissing = bookOnly && prefVoice?.source !== "book";
  const voiceScopeRow = prefLang ? (
    <div
      className="flex items-center gap-2 border-b border-mid-gray/30 px-1 py-1.5 text-xs"
      data-testid="voice-scope"
    >
      <button
        type="button"
        role="switch"
        aria-checked={bookOnly}
        aria-describedby="voice-scope-text"
        onClick={() => setBookOnly(!bookOnly)}
        className="flex min-h-8 shrink-0 cursor-pointer items-center gap-2 rounded px-1 text-text hover:bg-mid-gray/15"
        data-testid="voice-scope-book"
      >
        <span
          aria-hidden="true"
          className={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition-colors ${
            bookOnly
              ? "border-logo-primary bg-logo-primary"
              : "border-mid-gray/60 bg-mid-gray/25"
          }`}
        >
          <span
            className={`absolute h-3.5 w-3.5 rounded-full bg-white shadow transition-transform ${
              bookOnly ? "translate-x-[18px]" : "translate-x-[2px]"
            }`}
          />
        </span>
        <span className="font-medium">{t("tts.voices.scope.bookOnly")}</span>
      </button>
      <span
        id="voice-scope-text"
        className="min-w-0 flex-1 text-right text-text/70"
        data-testid="voice-scope-text"
      >
        {bookVoiceMissing
          ? t("tts.voices.scope.bookMissing", { language: langName(prefLang) })
          : bookOnly
            ? t("tts.voices.scope.book", { language: langName(prefLang) })
            : t("tts.voices.scope.lang", { language: langName(prefLang) })}
      </span>
    </div>
  ) : null;

  /**
   * Welcher Text gerade im Feld steht — und damit auch, was das Abspielen
   * spricht. Das Original wird NIE ueberschrieben: die Uebersetzung liegt
   * daneben, nicht darin.
   */
  /** Gehört der Feldinhalt zur Auswahl (Seite, Original, Sprache)? Sonst wird
   *  er weder angezeigt noch kopiert (lva#1256: kein Fremdtext). */
  const feldGehoert =
    translationFor.current === translationKey(text, targetLang) &&
    feldSeite.current === activePage;
  const spokenText =
    tab === "original"
      ? text
      : tab === "translation"
        ? feldGehoert
          ? (translation ?? "")
          : ""
        : openDocId && docLoadedFor === openDocId
          ? summary
          : "";
  // Vorspann überspringen (Patrick 05.11.2026): ohne gemerkte Stelle beginnt
  // Play beim ersten echten Inhalt, nicht bei Titelei, Inhalt oder Impressum.
  const [readPreface, setReadPreface] = usePersistentState<"1" | "0">(
    "tts.reader.readPreface",
    "1",
    (v) => v === "1" || v === "0",
  );
  // Nicht in KI-Dokumenten und nicht, während die Übersetzung noch einläuft.
  const startApplies = !(
    tab === "summary" ||
    (tab === "translation" && translating)
  );
  /** Startpunkt jetzt berechnen (Play): auch in der Bearbeiten-Ansicht. */
  const startNow = () =>
    startApplies
      ? bookStart(spokenText, { readPreface: readPreface === "1" }).offset
      : 0;
  textRef.current = text;
  targetLangRef.current = targetLang;
  translationRef.current = translation ?? "";
  summaryRef.current = summary;
  /** Übersetzung läuft und wird im Reiter gezeigt: der Text ist schreibgeschützt. */
  const streaming = translating && tab === "translation";
  const setSpokenText = useCallback(
    (next: string) => {
      if (tab === "original") setText(next);
      else if (tab === "translation") korrigiereRef.current(next);
      else setSummary(next);
    },
    [tab],
  );
  // Buchansicht (lva#148): Lesen ist die Standardansicht, Bearbeiten der
  // Chip-Editor. Ohne Text gibt es nichts zu lesen — dann gilt Bearbeiten.
  const [viewModeStored, setViewMode] = usePersistentState<"read" | "edit">(
    "tts.view",
    "read",
    (v) => v === "read" || v === "edit",
  );
  // Wirksame Ansicht: beim Öffnen einer Seite (und nach dem Laden eines
  // Dokuments) gilt die gemerkte Wahl, solange es Text gibt. Tippen schaltet
  // NIE um — sonst verschwände der Editor beim ersten Buchstaben.
  const [modeNow, setModeNow] = useState<"read" | "edit">("edit");
  const viewMode: "read" | "edit" =
    (modeNow === "read" || streaming) && spokenText.trim().length > 0
      ? "read"
      : "edit";
  // Nur in der Leseansicht laufend berechnen: im Editor ändert jeder
  // Tastendruck den Text, und der Startpunkt wird erst beim Abspielen gebraucht.
  const textStart = useMemo(
    () =>
      viewMode === "read" && startApplies
        ? bookStart(spokenText, { readPreface: readPreface === "1" })
        : { offset: 0, hasPreface: false },
    [viewMode, startApplies, spokenText, readPreface],
  );
  const textStartRef = useRef(0);
  /** Letztes Ziel eines Absatzsprungs (lva#781), für schnelle Folgeklicks. */
  const paragraphPendingRef = useRef<{ at: number; t: number } | null>(null);
  textStartRef.current = textStart.offset;
  const chooseViewMode = (mode: "read" | "edit") => {
    setViewMode(mode);
    setModeNow(mode);
  };
  openModeRef.current = (loaded: string) =>
    setModeNow(viewModeStored === "read" && loaded.trim() ? "read" : "edit");
  const [twoPagesStored, setTwoPages] = usePersistentState<"1" | "0">(
    "tts.reader.two",
    "1",
  );
  const [fontStored, setFontSize] = usePersistentState<string>(
    "tts.reader.font",
    "18",
    (v) => /^\d{2}$/.test(v),
  );
  const [speakersShown, setSpeakersShown] = usePersistentState<"1" | "0">(
    "tts.reader.speakers",
    "1",
  );
  // Rechtschreibprüfung im Editor (Editor-Menü), Standard an.
  const [spellStored, setSpellStored] = usePersistentState<"1" | "0">(
    "tts.editor.spell",
    "1",
  );
  // Beim Einfügen bereinigen (Editor-Menü > Bereinigen), gerätelokal, Standard an.
  const [pasteStored, setPasteStored] = usePersistentState<"1" | "0">(
    "paste.cleanup",
    "1",
  );
  const [fontFamily, setFontFamily] = usePersistentState<ReaderFont>(
    "tts.reader.family",
    "book",
    (v) => READER_FONTS.some((f) => f.value === v),
  );
  const [readerTheme, setReaderTheme] = usePersistentState<ReaderTheme>(
    "tts.reader.theme",
    "auto",
    (v) => READER_THEMES.some((th) => th.value === v),
  );
  // Sonnen-Knopf: bewusst nicht gemerkt — wach halten gilt nur, solange man
  // liest, und soll nach einem Neustart nicht still weiterlaufen.
  const [keepAwake, setKeepAwake] = useState(false);
  const awakeShift = useKeepAwake(keepAwake);
  const toggleKeepAwake = (on: boolean) => {
    setKeepAwake(on);
    // Im Vollbild ist nur die Lesespalte sichtbar, Meldungen nicht: der
    // Hinweis kommt beim nächsten Einschalten außerhalb des Vollbilds.
    if (on && !document.fullscreenElement && !readerFill)
      toast.info(t("tts.reader.keepAwakeHint"), { duration: 8000 });
  };
  const readerFrameRef = useRef<HTMLDivElement | null>(null);
  // Lese-Vollbild (Patrick 01.11. 23:16): füllt das App-Fenster, so groß es
  // gerade ist, ohne es zu maximieren. Echtes Bildschirm-Vollbild nur auf
  // Wunsch mit F11.
  const [readerFill, setReaderFill] = useState(false);
  const [screenFull, setScreenFull] = useState(false);
  const fullscreen = readerFill || screenFull;
  useEffect(() => {
    const onChange = () => {
      const on =
        document.fullscreenElement !== null &&
        document.fullscreenElement === readerFrameRef.current;
      setScreenFull(on);
      // Echtes Vollbild beendet (F11, Escape des Systems): ganz zurück.
      if (!on) setReaderFill(false);
    };
    document.addEventListener("fullscreenchange", onChange);
    return () => document.removeEventListener("fullscreenchange", onChange);
  }, []);
  const toggleFullscreen = () => {
    if (document.fullscreenElement) {
      void document.exitFullscreen().catch(() => undefined);
      setReaderFill(false);
      return;
    }
    setReaderFill((on) => !on);
  };
  useEffect(() => {
    if (viewMode !== "read" || !sectionActive) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "F11") {
        e.preventDefault();
        if (document.fullscreenElement) {
          void document.exitFullscreen().catch(() => undefined);
        } else {
          setReaderFill(true);
          void readerFrameRef.current
            ?.requestFullscreen()
            .catch(() => undefined);
        }
        return;
      }
      // Escape beendet das Lese-Vollbild im Fenster, wenn nichts anderes
      // (Menü, Dialog) die Taste schon genommen hat.
      if (e.key === "Escape" && readerFill && !document.fullscreenElement) {
        if (e.defaultPrevented) return;
        setReaderFill(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [viewMode, readerFill, sectionActive]);
  useEffect(() => {
    if (viewMode !== "read") setReaderFill(false);
  }, [viewMode]);
  const [follow, setFollow] = useState(true);
  const [pageInfo, setPageInfo] = useState<ReaderPageInfo | null>(null);
  const readerApiRef = useRef<ReaderViewApi | null>(null);
  const [revealed, setRevealed] = useState<SourceRange | null>(null);
  const readerBlocks = useMemo(
    () => parseReaderDoc(spokenText, speakers),
    [spokenText, speakers],
  );
  const locatorRef = useRef<SentenceLocator | null>(null);
  const locator = useMemo(() => new SentenceLocator(readerBlocks), [readerBlocks]);
  locatorRef.current = locator;
  const [readRange, setReadRange] = useState<SourceRange | null>(null);
  const readRangeRef = useRef<SourceRange | null>(null);
  readRangeRef.current = readRange;
  /** Zuletzt geortete Meldung; null nach Start einer neuen Sitzung. */
  const lastLocated = useRef<{
    sentence: string;
    index: number | null;
    locator: SentenceLocator;
  } | null>(null);
  useEffect(() => {
    if (!currentSentence || !sessionHere()) {
      if (!currentSentence) setReadRange(null);
      return;
    }
    const last = lastLocated.current;
    // Dieselbe Meldung (der Fortschritt setzt den Index nur zurück) nicht
    // erneut suchen: die Vorwärtssuche träfe sonst ein späteres Vorkommen.
    if (
      last &&
      last.locator === locator &&
      last.sentence === currentSentence &&
      (currentIndex === null || currentIndex === last.index)
    ) {
      return;
    }
    if (!last) {
      // Erste Meldung der Sitzung in dieser Ansicht — frisch gestartet oder
      // eben aus einem anderen App-Bereich zurück: ab der Stelle der Sitzung.
      locator.reset(readerSession.rangeStart ?? 0);
    } else if (last.locator !== locator) {
      // Neuer Text oder Sprecher während der Wiedergabe: an der bisherigen
      // Stelle weitersuchen, nicht am Anfang.
      locator.reset(readRangeRef.current?.start ?? readerSession.rangeStart ?? 0);
    } else if (
      last &&
      currentIndex !== null &&
      last.index !== null &&
      currentIndex < last.index
    ) {
      // Ein Sprung zurück: von vorn suchen, sonst träfe die Vorwärtssuche den
      // nächsten gleichlautenden Satz.
      locator.reset(0);
    }
    lastLocated.current = {
      sentence: currentSentence,
      index: currentIndex ?? last?.index ?? null,
      locator,
    };
    const range = locator.locate(currentSentence);
    if (range) readerSession.rangeStart = range.start;
    setReadRange(range);
  }, [currentSentence, currentIndex, locator, tab]);
  useEffect(() => {
    if (speakProgress === null && !speaking) setReadRange(null);
  }, [speakProgress, speaking]);
  // Weiterlesen (lva#148): die gelesene Stelle je Seite und Reiter merken.
  const resumeKey = `${activePage ?? "-"}:${
    tab === "translation"
      ? `translation:${targetLang}`
      : tab === "summary" && openDocId
        ? `doc:${openDocId}`
        : tab
  }`;
  const resumeKeyRef = useRef(resumeKey);
  resumeKeyRef.current = resumeKey;
  const sessionResumeKey = SESSION_RESUME_KEY;
  const [resumeAt, setResumeAt] = useState<number | null>(null);
  useEffect(() => {
    setResumeAt(loadResumePoint(resumeKey, spokenText));
  }, [resumeKey, spokenText]);
  useEffect(() => {
    if (!readRange || sessionResumeKey.current !== resumeKeyRef.current) return;
    saveResumePoint(resumeKeyRef.current, spokenText, readRange.start);
    setResumeAt(loadResumePoint(resumeKeyRef.current, spokenText));
    // spokenText bewusst nicht: gespeichert wird beim Satzwechsel.
  }, [readRange]);
  const forgetResumePoint = (key: string = resumeKeyRef.current) => {
    clearResumePoint(key);
    if (key === resumeKeyRef.current) setResumeAt(null);
  };
  // Zu Ende gelesen: beim nächsten Play wieder von vorn.
  useEffect(() => {
    if (
      speakProgress &&
      speakProgress.total > 0 &&
      speakProgress.position >= speakProgress.total &&
      sessionResumeKey.current !== null
    ) {
      forgetResumePoint(sessionResumeKey.current);
    }
  }, [speakProgress]);
  // Seite der gemerkten Stelle; pageInfo löst nach jedem Umbruch neu aus.
  const resumePage = useMemo(() => {
    if (resumeAt === null || pageInfo === null) return null;
    const p = readerApiRef.current?.pageOfOffset(resumeAt);
    return p === null || p === undefined ? null : p + 1;
  }, [resumeAt, pageInfo]);
  // Inhaltsverzeichnis: Überschriften der offenen Seite; aktuelles Kapitel
  // nach der gelesenen Stelle, sonst nach der sichtbaren Seite.
  const contents = useMemo(() => buildContents(readerBlocks), [readerBlocks]);
  const book = useMemo(() => bookInfo(readerBlocks), [readerBlocks]);
  const startProps = {
    startAt: textStart.offset > 0 ? textStart.offset : undefined,
    readPreface: textStart.hasPreface ? readPreface === "1" : undefined,
    onReadPreface: (on: boolean) => setReadPreface(on ? "1" : "0"),
  };
  // Buchdaten per ISBN (lva#149): Vorschlag aus dem Impressum, Abfrage erst
  // im Dialog auf Knopfdruck, Übernahme erst nach Bestätigung.
  const [isbnOpen, setIsbnOpen] = useState(false);
  const isbnGuess = useMemo(
    () => (isbnOpen ? findIsbn(text) : ""),
    [isbnOpen, text],
  );
  // Nach dem Commit messen: im Render stünde noch das DOM des alten Umbruchs.
  const [chapterIndex, setChapterIndex] = useState(-1);
  const [contentsPages, setContentsPages] = useState<(number | null)[]>([]);
  useEffect(() => {
    const api = readerApiRef.current;
    setContentsPages(contents.map((e) => api?.pageOfOffset(e.start) ?? null));
    if (contents.length === 0) {
      setChapterIndex(-1);
      return;
    }
    const reading =
      readRange && sessionResumeKey.current === resumeKey ? readRange.start : null;
    const shown =
      pageInfo !== null ? (api?.offsetOfPage(pageInfo.page) ?? null) : null;
    const at = reading ?? shown;
    setChapterIndex(at === null ? -1 : chapterAt(contents, at));
  }, [contents, readRange, pageInfo, resumeKey]);
  const playerChapters = useMemo(
    () =>
      contents.map((e, i) => ({
        title: e.title,
        level: e.level,
        page: contentsPages[i] ?? null,
      })),
    [contents, contentsPages],
  );
  const goToChapter = (entry: ContentsEntry) => {
    setFollow(false);
    readerApiRef.current?.revealOffset(entry.start);
  };
  // Suche im Buch (lva#476): zur Fundstelle blättern und sie markieren.
  const [findHit, setFindHit] = useState<SourceRange | null>(null);
  const goToSearchHit = useCallback((hit: SourceRange | null) => {
    setFindHit(hit ? { start: hit.start, end: hit.end } : null);
    if (!hit) return;
    setFollow(false);
    readerApiRef.current?.revealOffset(hit.start);
  }, []);
  // Lesezeichen je Seite und Reiter.
  const [bookmarks, setBookmarks] = useState<Bookmark[]>([]);
  useEffect(() => {
    setBookmarks(loadBookmarks(resumeKey, spokenText));
  }, [resumeKey, spokenText]);
  const addBookmarkHere = () => {
    // Beim Vorlesen die gelesene Stelle, sonst der Anfang der sichtbaren Seite.
    const reading =
      readRange && sessionResumeKey.current === resumeKey ? readRange.start : null;
    const shown = pageInfo
      ? readerApiRef.current?.offsetOfPage(pageInfo.currentPage ?? pageInfo.page)
      : null;
    const at = reading ?? shown ?? 0;
    addBookmark(resumeKey, spokenText, at);
    setBookmarks(loadBookmarks(resumeKey, spokenText));
    toast.success(t("tts.reader.bookmarkSet"));
  };
  const goToBookmark = (b: Bookmark) => {
    // Aufschlagen und als Weiterlesen-Stelle merken: Play liest ab dort.
    setFollow(false);
    readerApiRef.current?.revealOffset(b.offset);
    // Ein Lesezeichen am Anfang heißt: Play beginnt vorn (am Anfang des Inhalts).
    if (b.offset <= 0) {
      forgetResumePoint(resumeKey);
      return;
    }
    saveResumePoint(resumeKey, spokenText, b.offset);
    setResumeAt(loadResumePoint(resumeKey, spokenText));
  };
  const dropBookmark = (b: Bookmark) => {
    removeBookmark(resumeKey, b.id);
    setBookmarks(loadBookmarks(resumeKey, spokenText));
  };
  // Gespräch mit dem Buch (lva#309): Reiter „Gespräch“ in der rechten Spalte, nur
  // im Originaltext der Leseansicht.
  const bookTalkAvailable =
    viewMode === "read" && tab === "original" && !!activePage;
  const [talkStored, setTalkStored] = usePersistentState<"1" | "0">(
    "tts.talkOpen",
    "0",
    (v): v is "1" | "0" => v === "1" || v === "0",
  );
  // Schmales Fenster: das Gespräch liegt im Blatt „Gespräch“, nie zugleich in
  // der Spalte (zwei Panels hätten zwei Mikrofone, zwei Tastenabfragen).
  const sheetsMode = useSyncExternalStore(
    (cb) => {
      const mq = window.matchMedia(BOOK_SHEETS_QUERY);
      mq.addEventListener("change", cb);
      return () => mq.removeEventListener("change", cb);
    },
    () => window.matchMedia(BOOK_SHEETS_QUERY).matches,
    () => false,
  );
  const [sheet, setSheet] = useState<BookSheet | null>(null);
  const talkShown = bookTalkAvailable && !sheetsMode && talkStored === "1";
  // Der Leser zeigt eine Ansicht: die Lesegrenze steigt nur, wenn der Nutzer
  // sequentiell weiterblättert und die Ansicht an die Grenze anschließt (Plan
  // §3.0); Sprünge heben sie nie (Fortschrittsspeicher, `liftedFrontier`).
  useEffect(() => {
    if (!bookTalkAvailable || !activePage || !pageInfo || !spokenText) return;
    const api = readerApiRef.current;
    if (!api) return;
    // Die erste Seite beginnt am Textanfang (davor kann nur Auszeichnung stehen).
    const start = pageInfo.page === 0 ? 0 : api.offsetOfPage(pageInfo.page);
    const nextPage = pageInfo.page + pageInfo.perView;
    const end =
      nextPage >= pageInfo.pages ? spokenText.length : api.offsetOfPage(nextPage);
    if (start === null || end === null) return;
    raiseFrontier(
      textProgressKey(activePage),
      { start, end, sequential: pageInfo.turnedTo === pageInfo.page },
      spokenText.length,
    );
  }, [bookTalkAvailable, activePage, pageInfo, spokenText]);
  const frontierOfBook = useCallback(
    () => (activePage ? bookFrontier(activePage) : undefined),
    [activePage],
  );
  // Sprung aus einem Beleg: der Satz bleibt 3 Sekunden über die Live-Hervorhebung markiert.
  const [flash, setFlash] = useState<SourceRange | null>(null);
  const flashTimer = useRef<number | null>(null);
  const talkHostImpl: BookTalkHost = {
    isReading: () => speaking,
    position: () => readRange?.start ?? resumeAt,
    pauseReading: () => {
      talkPausedFor.current = activePage;
      pauseSpeaking();
    },
    // Nur dasselbe Buch und nur, solange die Seite besteht: das Ende des
    // Gesprächs (Spalte zu, Buchwechsel) darf nichts Fremdes vorlesen.
    resumeReading: () => {
      if (!talkAlive.current || talkPausedFor.current !== activePage) return;
      void speakNow();
    },
    readFrom: (offset) => {
      setFollow(true);
      void speakFrom(offset, false);
    },
    jumpTo: (spot: BookSpot) => {
      setFollow(true);
      readerApiRef.current?.revealOffset(spot.start);
      setFlash({ start: spot.start, end: spot.end });
      if (flashTimer.current !== null) window.clearTimeout(flashTimer.current);
      flashTimer.current = window.setTimeout(() => {
        flashTimer.current = null;
        setFlash(null);
      }, 3000);
    },
  };
  const talkPausedFor = useRef<string | null>(null);
  const talkAlive = useRef(true);
  useEffect(() => {
    talkAlive.current = true;
    return () => {
      talkAlive.current = false;
    };
  }, []);
  const talkHostRef = useRef(talkHostImpl);
  talkHostRef.current = talkHostImpl;
  const talkHost = useMemo<BookTalkHost>(
    () => ({
      isReading: () => talkHostRef.current.isReading(),
      position: () => talkHostRef.current.position(),
      pauseReading: () => talkHostRef.current.pauseReading(),
      resumeReading: () => talkHostRef.current.resumeReading(),
      readFrom: (o) => talkHostRef.current.readFrom(o),
      jumpTo: (spot) => talkHostRef.current.jumpTo(spot),
    }),
    [],
  );
  useEffect(
    () => () => {
      if (flashTimer.current !== null) window.clearTimeout(flashTimer.current);
    },
    [],
  );
  const chapterStarts = useMemo(() => contents.map((e) => e.start), [contents]);
  const renderTalk = (onNavigate?: () => void) =>
    activePage ? (
      <BookTalkPanel
        key={activePage}
        bookId={activePage}
        text={spokenText}
        chapterStarts={chapterStarts}
        frontier={frontierOfBook}
        host={talkHost}
        onNavigate={onNavigate}
      />
    ) : null;
  // Fokus beim Reiterwechsel: nach dem Wechsel steht er auf dem neuen Reiter.
  const talkTabFocus = useRef<"talk" | "controls" | null>(null);
  const switchTalk = (to: "1" | "0") => {
    talkTabFocus.current = to === "1" ? "talk" : "controls";
    setTalkStored(to);
  };
  useEffect(() => {
    const want = talkTabFocus.current;
    if (!want) return;
    const id = want === "talk" ? "tts-tab-talk" : "tts-tab-talk-open";
    const el = document.querySelector<HTMLElement>(`[data-testid="${id}"]`);
    if (!el) return;
    talkTabFocus.current = null;
    el.focus();
  }, [talkStored]);
  // „G“ blendet das Gespräch ein und aus (nicht beim Tippen, nicht bei
  // gehaltener Taste). Läuft ein Sprachgespräch, beendet das erste „G“ es
  // (die Sprachsteuerung fängt die Taste vorher ab und markiert sie).
  useEffect(() => {
    if (!bookTalkAvailable) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key.toLowerCase() !== "g" || e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.repeat || e.defaultPrevented) return;
      if (isTextEntry(e.target) || inForeignDialog(e.target)) return;
      e.preventDefault();
      if (sheetsMode) {
        setSheet(sheet === "chat" ? null : "chat");
        return;
      }
      switchTalk(talkStored === "1" ? "0" : "1");
      if (rightHiddenStored === "1") setRightHidden("0");
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [bookTalkAvailable, talkStored, rightHiddenStored, sheetsMode, sheet]);

  // Beim Öffnen einer Seite die gemerkte Stelle aufschlagen.
  const revealedResumeFor = useRef<string | null>(null);
  useEffect(() => {
    if (viewMode !== "read" || !spokenText || pageInfo === null) return;
    if (revealedResumeFor.current === resumeKey) return;
    // Ohne gemerkte Stelle: beim ersten Inhalt aufschlagen (wie ein E-Reader).
    // Beim Startpunkt das „# “ überspringen: der Umbruch zählt es zur Seite davor.
    const start = textStartRef.current;
    const at =
      loadResumePoint(resumeKey, spokenText) ??
      (start > 0 ? skipHeadingMark(spokenText, start) : null);
    if (at === null) {
      revealedResumeFor.current = resumeKey;
      return;
    }
    // Erst als erledigt merken, wenn der Reader die Stelle wirklich zeigt:
    // ein abgebrochener Frame oder ein noch fehlender Reader versucht es neu.
    const id = window.requestAnimationFrame(() => {
      const api = readerApiRef.current;
      if (!api) return;
      api.revealOffset(at);
      revealedResumeFor.current = resumeKey;
    });
    return () => window.cancelAnimationFrame(id);
  }, [resumeKey, spokenText, viewMode, pageInfo]);
  /** Geschätzte Lesedauer bei Tempo 1: ~14 Zeichen je Sekunde. */
  const readEstimate = useMemo(
    () => Math.max(1, toSpokenScript(spokenText).replace(/<[^<>\n]{1,60}>|\[[^\]\n]*\]/g, "").length / 14),
    [spokenText],
  );
  const historyRef = useRef<{
    syncPresent: (key: string, value: string) => void;
  } | null>(null);
  const activePageRef = useRef<string | null>(null);
  activePageRef.current = activePage ?? null;

  // Buchteile (lva#150): Gehört die Seite zu einem Buch der Skript-Werkstatt,
  // liest das Vorlesen am Ende im nächsten Teil weiter — ohne Abriss, weil
  // die ersten Sätze des nächsten Teils schon vorberechnet sind, während der
  // laufende Teil ausklingt.
  const [books, setBooks] = useState<Book[]>([]);
  useEffect(() => {
    let live = true;
    commands
      .booksList()
      .then((r) => {
        if (live && r.status === "ok" && Array.isArray(r.data)) setBooks(r.data);
      })
      .catch(() => {
        /* ohne Bücherliste liest das Vorlesen nur den einen Teil */
      });
    return () => {
      live = false;
    };
  }, [pages]);
  const nextPart = useMemo(() => {
    if (!activePage) return null;
    for (const b of books) {
      const i = b.page_ids.indexOf(activePage);
      if (i < 0) continue;
      for (const id of b.page_ids.slice(i + 1)) {
        const page = pages.find((p) => p.id === id);
        if (page) return { id, title: page.title };
      }
    }
    return null;
  }, [books, activePage, pages]);
  const nextPartRef = useRef(nextPart);
  nextPartRef.current = nextPart;
  const tabRef = useRef(tab);
  tabRef.current = tab;
  /** Seite, deren Sitzung gerade läuft, und ob ihr Anlauf schon angefragt ist.
   *  Jede Sitzung hat ihr eigenes Objekt: eine später endende alte Sitzung
   *  darf die neue nicht abräumen. */
  type PartSession = { page: string; prefetched: boolean };
  const partSession = useRef<PartSession | null>(null);
  /** Seite der zuletzt gestarteten Sitzung — Play nach Pause setzt sie fort. */
  const lastSessionPage = SESSION_LAST_PAGE;
  /** Nach dem Seitenwechsel sofort weiterlesen (Seite, auf die gewechselt wurde). */
  const autoplayPage = useRef<string | null>(null);
  /** Der Autostart kam aus der Bibliothek („Weiterhören“), nicht vom
   *  Weiterlesen im nächsten Buchteil. */
  const libraryAutoplay = useRef(false);

  const startPartSession = (
    page: string | null = activePageRef.current,
  ): PartSession | null => {
    lastSessionPage.current = page;
    const session = page ? { page, prefetched: false } : null;
    partSession.current = session;
    return session;
  };
  const endPartSession = (session: PartSession | null) => {
    if (session && partSession.current === session) partSession.current = null;
  };

  // Die letzten Sätze laufen: den Anfang des nächsten Teils still vorberechnen.
  // Nur im Original — Übersetzung und Zusammenfassung lesen nicht weiter.
  useEffect(() => {
    const session = partSession.current;
    if (!session || session.prefetched || !nextPart || !speakProgress) return;
    if (session.page !== activePageRef.current) return;
    if (sessionTab.current !== "original" || tab !== "original") return;
    const { position, total } = speakProgress;
    if (total === 0 || position < Math.max(0, total - PART_LEAD_SENTENCES))
      return;
    session.prefetched = true;
    commands
      .pageStateLoad(nextPart.id)
      .then((r) => {
        // Inzwischen gestoppt oder neu gestartet: nichts mehr vorrechnen.
        if (partSession.current !== session) return;
        if (r.status !== "ok" || !r.data) return;
        let nextText = r.data;
        try {
          nextText = (JSON.parse(r.data) as { text?: string }).text ?? "";
        } catch {
          // Ältere Seiten speichern den Text roh.
        }
        if (!nextText.trim()) return;
        void commands.ttsPrefetchHead(
          canonicalizeTags(toSpokenScript(nextText)),
        );
      })
      .catch(() => {
        /* ohne Anlauf liest der nächste Teil trotzdem, nur mit Pause */
      });
  }, [speakProgress, nextPart, tab]);

  /**
   * Nach dem Ende einer Sitzung: war sie vollständig (letzter Satz gehört),
   * ist sie noch die aktuelle und gibt es einen nächsten Teil, dorthin
   * wechseln und weiterlesen.
   */
  const continueWithNextPart = (session: PartSession | null) => {
    if (!session || partSession.current !== session) return;
    partSession.current = null;
    const progress = speakProgressRef.current;
    const next = nextPartRef.current;
    if (!progress || progress.total === 0 || progress.position < progress.total)
      return;
    if (
      activePageRef.current !== session.page ||
      !next ||
      sessionTab.current !== "original" ||
      tabRef.current !== "original"
    ) {
      if (readerOrigin) publishReaderEnded();
      return;
    }
    autoplayPage.current = next.id;
    setActivePage(next.id);
    toast(t("tts.parts.next", { title: next.title }));
  };
  // Woanders hingewechselt, bevor der nächste Teil geladen war: kein
  // Weiterlesen mehr, auch nicht, wenn die Seite später von Hand geöffnet wird.
  useEffect(() => {
    if (autoplayPage.current && autoplayPage.current !== activePage)
      autoplayPage.current = null;
  }, [activePage]);
  // Bibliothek (lva#152): „Weiterhören“ öffnet die Seite und liest sofort.
  useEffect(() => {
    if (!sectionActive) return;
    const page = takeLibraryAutoplay();
    if (page && page === storedActivePage()) {
      autoplayPage.current = page;
      libraryAutoplay.current = true;
    }
    // Nur beim Öffnen (Sichtbarwerden) von Vorlesen.
  }, [sectionActive]);
  // Bibliothek (lva#205): Kurzbuch öffnen, vorlesen oder erstellen, sobald
  // die Seite geladen ist (zum Erstellen auch die Vorlagen).
  const libraryKiDoc = useRef<LibraryKiDocRequest | null>(null);
  useEffect(() => {
    if (!sectionActive) return;
    const req = takeLibraryKiDoc();
    if (req) libraryKiDoc.current = req;
    // Nur beim Öffnen (Sichtbarwerden) von Vorlesen.
  }, [sectionActive]);
  useEffect(() => {
    const req = libraryKiDoc.current;
    if (!req) return;
    if (req.page !== activePage) {
      // Eine andere Seite ist geladen: den Auftrag verwerfen – außer die
      // Bibliothek hat die Zielseite gerade erst gesetzt (KeepAlive).
      if (pageLoaded.current && req.page !== storedActivePage())
        libraryKiDoc.current = null;
      return;
    }
    if (!pageLoaded.current) return;
    if ("doc" in req) {
      libraryKiDoc.current = null;
      if (req.play) docAutoplay.current = req.doc;
      openKiDocument(req.doc);
      return;
    }
    const template = kiDocs.templates.find((x) => x.id === KURZBUCH_TEMPLATE_ID);
    if (!template) return;
    libraryKiDoc.current = null;
    createKiDocument(
      { kind: "book" },
      t("tts.kiDocs.src.book"),
      template,
      req.lang ?? "",
    );
  }, [pageLoadTick, activePage, kiDocs.templates, sectionActive]);
  // Der nächste Teil ist geladen: vorlesen. `pageLoadTick` zählt jedes
  // fertige Laden mit — sonst liefe das bei gleichem Text nie an.
  useEffect(() => {
    if (!autoplayPage.current || autoplayPage.current !== activePage) return;
    if (!pageLoaded.current) return;
    // „Weiterhören“ aus der Bibliothek meint das Buch selbst: steht die Seite
    // (erhalten, KeepAlive) auf Übersetzung oder KI-Dokument, erst zurück
    // zum Original; der Effekt läuft mit dem neuen Reiter erneut.
    if (libraryAutoplay.current && tab !== "original") {
      setTab("original");
      return;
    }
    autoplayPage.current = null;
    libraryAutoplay.current = false;
    // Liest Vorlesen diese Seite schon (im Hintergrund weiter), nicht neu
    // starten.
    if (speaking) return;
    // Nur im Originaltext und nur, wenn es etwas zu lesen gibt: eine
    // Übersetzung oder Zusammenfassung des nächsten Teils liest niemand
    // ungefragt vor.
    if (tab !== "original" || !spokenText.trim()) return;
    void speakNow();
    // speakNow liest den aktuellen Stand; neu laufen soll das nur, wenn der
    // gewechselte Teil fertig geladen ist – oder Vorlesen wieder sichtbar
    // wird (dieselbe, schon geladene Seite aus der Bibliothek).
  }, [pageLoadTick, activePage, tab, spokenText, sectionActive]);

  // KI-Dokumente (lva#183) ------------------------------------------------
  const saveOpenDoc = useCallback(
    async (page: string, id: string, value: string) => {
      const r = await commands.bookAiDocumentUpdate(page, id, null, value);
      if (r.status === "error") toast.error(kiErrorText(r.error, t));
    },
    [t],
  );
  /** Ausstehende Änderung sofort sichern – unter ihrer eigenen Seite. */
  const flushDocSave = useCallback(async () => {
    const pending = pendingDocSave.current;
    if (!pending) return;
    pendingDocSave.current = null;
    if (pending.value === docSaved.current) return;
    docSaved.current = pending.value;
    await saveOpenDoc(pending.page, pending.id, pending.value);
  }, [saveOpenDoc]);
  // Änderungen von Hand gebündelt sichern.
  useEffect(() => {
    if (!docLoaded || docLoaded.page !== activePage) return;
    if (summary === docSaved.current) return;
    pendingDocSave.current = { ...docLoaded, value: summary };
    const handle = window.setTimeout(() => void flushDocSave(), 600);
    return () => window.clearTimeout(handle);
  }, [docLoaded, activePage, summary, flushDocSave]);
  // Seitenwechsel: Ausstehendes sichern, das Dokument der alten Seite schließen.
  // Beim Verlassen von Vorlesen ebenso.
  useEffect(() => {
    void flushDocSave();
    setDocLoaded(null);
    setSummary("");
    setOpenDocId(null);
    docAutoplay.current = null;
  }, [activePage, flushDocSave]);
  useEffect(() => () => void flushDocSave(), [flushDocSave]);

  // KeepAlive (Patrick 03.11.): Früher lud das Neu-Einhängen alles frisch.
  // Verdeckt: KI-Dokument sofort sichern. Wieder sichtbar: Seitenliste still
  // auffrischen und den Text übernehmen, falls die Bibliothek ihn inzwischen
  // geändert hat (Zusammenführen, Bereinigen, Transkript) – ohne Leeren,
  // ohne Aufblinken; eine eigene, noch nicht gesicherte Änderung hat Vorrang.
  // `textRef` (oben) trägt den aktuellen Text.
  const wasVisible = useRef(sectionActive);
  useEffect(() => {
    const was = wasVisible.current;
    wasVisible.current = sectionActive;
    if (!sectionActive) {
      if (was) void flushDocSave();
      return;
    }
    if (was) return;
    void reloadPages();
    const page = activePage;
    if (!page || !pageLoaded.current || storedActivePage() !== page) return;
    void store.read(page).then((read) => {
      if (!read || !read.text) return;
      if (savePending.current || storedActivePage() !== page) return;
      // Ein wiederhergestellter, noch nicht gespeicherter Stand behält Vorrang:
      // die Oberfläche hält ihn schon, die Datei ist älter. Nichts übernehmen,
      // das Sichern erneut anstoßen.
      if (read.unsaved) {
        setRescueTick((n) => n + 1);
        return;
      }
      try {
        const state = JSON.parse(read.text) as { text?: unknown };
        if (typeof state.text === "string" && state.text !== textRef.current)
          setText(state.text);
      } catch {
        /* alter Klartext-Stand: unverändert lassen */
      }
    });
    // Nur beim Wechsel der Sichtbarkeit.
  }, [sectionActive]);

  // Offenes Dokument laden – erst, wenn die Seite geladen ist. Fehlt es
  // (gelöscht, anderes Gerät), zurück zur Liste.
  useEffect(() => {
    const page = activePage;
    const id = openDocId;
    if (!page || !id || !pageLoaded.current) return;
    if (docLoaded && docLoaded.page === page && docLoaded.id === id) return;
    let alive = true;
    void commands.bookAiDocumentText(page, id).then((r) => {
      if (!alive || activePageRef.current !== page) return;
      if (openDocIdRef.current !== id) return;
      if (r.status !== "ok") {
        if (docAutoplay.current === id) docAutoplay.current = null;
        setOpenDocId(null);
        return;
      }
      docSaved.current = r.data;
      // Laden ist kein Bearbeitungsschritt (Rückgängig ließe sonst ein leeres
      // Dokument zurück).
      historyRef.current?.syncPresent(`${page}:summary:${id}`, r.data);
      setSummary(r.data);
      setDocLoaded({ page, id });
      // Ein geöffnetes Dokument (Kurzbuch & Co.) zeigt die gemerkte Ansicht,
      // wie eine Seite beim Öffnen. Vorher blieb es im Bearbeiten-Modus, den
      // der leere Text vor dem Laden erzwungen hatte (Patrick 02.11.2026).
      openModeRef.current?.(r.data);
    });
    return () => {
      alive = false;
    };
  }, [activePage, openDocId, docLoaded, pageLoadTick]);

  const openKiDocument = (id: string | null) => {
    // Ausstehende Änderung des bisherigen Dokuments nicht verlieren.
    void flushDocSave();
    setDocLoaded(null);
    setSummary("");
    setOpenDocId(id);
    if (id) setTab("summary");
    if (!id) void kiDocs.reload();
  };

  // Alte Zusammenfassung einmalig als KI-Dokument übernehmen – nur für die
  // Seite, zu der sie gehört, und erst, wenn diese fertig geladen ist.
  const migrating = useRef<string | null>(null);
  useEffect(() => {
    const legacy = legacySummary;
    if (!legacy || legacy.page !== activePage || !pageLoaded.current) return;
    if (migrating.current === legacy.page) return;
    migrating.current = legacy.page;
    void commands
      .bookAiDocumentImport(legacy.page, t("tts.kiDocs.legacyTitle"), legacy.text)
      .then(async (r) => {
        migrating.current = null;
        if (r.status !== "ok") return;
        if (activePageRef.current === legacy.page) {
          // Die Sicherung der Seite schreibt danach `summary: ""`.
          setLegacySummary((cur) => (cur === legacy ? null : cur));
          void kiDocs.reload();
          if (tabRef.current === "summary" && !openDocIdRef.current)
            setOpenDocId(r.data.id);
          return;
        }
        // Inzwischen auf einer anderen Seite: dort den alten Text austragen,
        // in der Kette (frisch lesen, Feld ändern, schreiben): Rohfassungen
        // bleiben, wie sie gesichert sind. Ein zweiter Import bliebe ohnehin
        // folgenlos (der Kern erkennt denselben Text wieder).
        await store.mutate(
          legacy.page,
          (state) => {
            if (state.summary !== legacy.text) return false;
            state.summary = "";
            return true;
          },
          { refuseOpen: true },
        );
      });
  }, [activePage, legacySummary, pageLoadTick]);

  // „Hören“ auf einer Karte: Dokument öffnen und vorlesen, sobald es geladen ist.
  useEffect(() => {
    if (!docAutoplay.current || docAutoplay.current !== openDocId) return;
    if (docLoadedFor !== openDocId || tab !== "summary") return;
    docAutoplay.current = null;
    if (spokenText.trim()) void speakNow();
  }, [openDocId, docLoadedFor, tab, spokenText]);

  const createKiDocument: React.ComponentProps<
    typeof KiDocumentDialog
  >["onCreate"] = (source, label, template, targetLang) => {
    setKiDialogOpen(false);
    openKiDocument(null);
    setTab("summary");
    const page = activePage;
    if (!page) return;
    // Der Kern liest den Buchtext aus state.json; die Sicherung dort läuft
    // gebündelt. Vorher den aktuellen Stand schreiben, damit Bereichsgrenzen
    // zum Text passen.
    void savePageState(page, pageStateJson())
      .then(
        () => kiDocs.create(source, label, template, targetLang),
        () => {
          // Ohne gesicherten Stand stimmen die Bereichsgrenzen nicht: abbrechen.
          toast.error(t("tts.pageSaveFailed"));
          return null;
        },
      )
      .then((r) => {
      if (!r) return;
      if ("error" in r) {
        if (r.error === "book_ai:cancelled")
          toast.info(kiErrorText(r.error, t));
        else toast.error(kiErrorText(r.error, t));
        return;
      }
      toast.success(t("tts.kiDocs.created", { title: r.doc.title }));
      // Nur öffnen, wenn man noch in der Liste derselben Seite steht.
      if (
        activePageRef.current === page &&
        tabRef.current === "summary" &&
        !openDocIdRef.current
      )
        setOpenDocId(r.doc.id);
    });
  };
  const playingDocId =
    speaking && sessionTab.current === "summary" ? sessionDocId.current : null;
  const openDoc = openDocId
    ? (kiDocs.docs.find((d) => d.id === openDocId) ?? null)
    : null;
  const activePageTitle = pages.find((p) => p.id === activePage)?.title ?? "";
  // lva#1011: Wiedergabeleiste der Bibliothek. Gemeldet wird nur, solange ein
  // Buch aus der Bibliothek liest oder angehalten ist; Play/Pause läuft über die
  // Bedienung dieser Seite, damit Sitzung und Fortschritt stimmig bleiben.
  const playingPage = lastSessionPage.current ?? activePage;
  const libraryPlaying =
    readerOrigin &&
    readerSession.active &&
    (speaking || canResume) &&
    originCovers(readerOrigin, playingPage)
      ? {
          bookId: readerOrigin.bookId,
          title: readerOrigin.title,
          speaking,
          detail: sentenceCounter
            ? t("tts.reader.sentenceOf", {
                position: sentenceCounter.position,
                count: sentenceCounter.total,
              })
            : null,
        }
      : null;
  // Die Leiste bedient die laufende Sitzung, egal welcher Reiter gerade offen
  // ist: Fortsetzen nimmt die angehaltene Sitzung wieder auf und startet nie
  // den geöffneten Text (Codex-Review #1021).
  const libraryToggle = useRef<() => void>(() => {});
  libraryToggle.current = speaking
    ? pauseSpeaking
    : () => {
        if (canResume) void resumeSpeaking();
      };
  useEffect(() => {
    publishReaderNowPlaying(libraryPlaying, () => libraryToggle.current());
  });
  useEffect(() => () => publishReaderNowPlaying(null, null), []);
  const kurzbuch = useMemo(
    () =>
      tab === "summary" && openDoc?.template_id === KURZBUCH_TEMPLATE_ID
        ? parseKurzbuch(spokenText)
        : null,
    [tab, openDoc?.template_id, spokenText],
  );
  const readingPosition = pageInfo ? readerApiRef.current?.offsetOfPage(pageInfo.currentPage ?? pageInfo.page) ?? 0 : 0;
  useReadingSession(
    voiceOwner && !voiceOwner.startsWith("page_") ? voiceOwner : null,
    `${activePage}:${tab}:${contentLang ?? "original"}:${openDocId ?? ""}`,
    kurzbuch ? "kurzbuch" : "text",
    "chars",
    !speaking && sectionActive && viewMode === "read",
    readingPosition,
  );
  // Bearbeitungshistorie je Seite und Reiter (Uebersetzung: je Sprache): Rueckgaengig/Wiederherstellen
  // ueber Knoepfe und Strg+Z/Strg+Y -- auch fuer programmatische
  // Aenderungen (Auto-Tagging, Aufbereiten, Ersetzen, Skript-Pruefung).
  /** Gehört der Feldinhalt zur gewählten Seite, Sprache und zum Original? Bis
   *  der Treffer dazu da ist, nimmt das Feld keine Eingaben an (lva#1249). */
  /** Gehört der Zustand des Felds zur gewählten Auswahl? */
  const feldWahl = automat.feld.art === "leer" ? null : automat.feld.wahl;
  const zustandHier =
    feldWahl !== null &&
    feldWahl.original === text &&
    feldWahl.lang === targetLang &&
    giltNoch(feldWahl);
  const feldFehler = fehlerDes(automat.feld);
  const lesefehlerAktiv = feldFehler !== null && zustandHier;
  /** Das Feld ist freigegeben (lva#1256), siehe `bearbeitbar`. Bearbeiten,
   *  Verlauf, Vorlesen und Export hängen daran. */
  const feldBereit =
    !seiteGesperrt &&
    automat === automatRef.current &&
    bearbeitbar(automat, wahlJetzt());
  /** Der Auftragsstand fehlt (beim Lesen oder bei der Wache): sichtbar machen
   *  und den Abbruch anbieten, sonst bliebe das Feld ohne Erklärung zu. */
  const auswahlSchluessel = `${pageLoadTick}\u0000${targetLang}\u0000${text}`;
  const standOffen =
    (automat.feld.art === "pruefen" &&
      automat.feld.unbekannt &&
      zustandHier) ||
    (translating &&
      wacheUnsicher !== null &&
      wacheUnsicher === auftragNr.current);
  const fremderAuftrag = (standOffen || translating) && abbruchFremd();
  const kennungHier =
    standOffen || translating ? abbruchKennung() : null;
  /** Abbruch im Hinweis: auch ein noch unbestätigter eigener Start. */
  const hinweisKennung =
    kennungHier ??
    (standOffen && !fremderAuftrag ? eigeneStartKennung() : null);
  const abbruchAngefordert = automat.abbruch === auswahlSchluessel;
  const markiertHier = automat.ungeprueft.has(
    markSchluessel(text, targetLang),
  );
  /** Vorlesen, Fortsetzen, Vorberechnen und Audioexport: im Übersetzungsreiter
   *  nur mit freigegebenem Feld; ein Teilstand wird nur angezeigt. */
  const sprechbar = !seiteGesperrt && (tab !== "translation" || feldBereit);

  const history = useTextHistory(
    tab === "translation"
      ? translationHistoryKey(activePage, text, targetLang)
      : tab === "summary"
        ? `${activePage ?? "-"}:summary:${openDocId ?? "-"}`
        : `${activePage ?? "-"}:${tab}`,
    spokenText,
    setSpokenText,
    // Ohne Freigabe ruht der Verlauf (lva#1256): ein Abschnitt des Streams wird
    // nie zu einem Schritt, den Rückgängig zurückholt.
    seiteGesperrt || (tab === "translation" && !feldBereit),
  );

  historyRef.current = history;

  /**
   * Skript-Pruefung des aktiven Reiters: Sprechermarker ohne Stimme und
   * Tags, die die aktive Engine nicht kennt. Ist der Schalter aus, wird
   * nicht geprueft und nichts angezeigt -- die Liste ist dann leer.
   */
  // Automatik (Schalter, Standard an): waehrend der Eingabe pruefen und im
  // Text unterstreichen -- wie die Rechtschreibpruefung in Office. Das
  // Korrekturpanel oeffnet erst per Knopf "Skript pruefen"; der Knopf
  // prueft auch bei abgeschaltetem Schalter (dann einmalig fuer diesen
  // Text). Die Analyse laeuft ueber den um 120 ms verzoegerten Text, damit
  // die Textarea nie auf sie wartet (Zweitmeinung 21.09.2026: Debounce +
  // Zwei-Zeiger-Zuordnung reichen fuer 100 KB; Zeilen-Cache nur bei Bedarf).
  const [manualCheck, setManualCheck] = useState<string | null>(null);
  // Das Panel bleibt offen, bis man es schliesst -- auch ueber Seiten- und
  // Reiterwechsel hinweg (localStorage: Bequemlichkeit je Rechner).
  const [panelOpen, setPanelOpenState] = useState<boolean>(() => {
    try {
      return window.localStorage.getItem("lv-script-check-panel") === "1";
    } catch {
      return false;
    }
  });
  const setPanelOpen = (open: boolean) => {
    setPanelOpenState(open);
    try {
      window.localStorage.setItem("lv-script-check-panel", open ? "1" : "0");
    } catch {
      // egal
    }
  };
  const scriptCheckAuto = getSetting("tts_script_check") ?? true;
  const scriptCheckOn = scriptCheckAuto || manualCheck === spokenText;
  const scriptEngine = engineCaps.scriptEngine;
  const debouncedText = useDebouncedValue(spokenText, 120);
  const scriptFindings = useMemo<ScriptFinding[]>(
    () =>
      scriptCheckOn ? checkScript(debouncedText, speakers, scriptEngine) : [],
    [scriptCheckOn, debouncedText, speakers, scriptEngine],
  );

  const editorFindings = useMemo<ChipEditorFinding[] | undefined>(
    () =>
      scriptCheckOn
        ? scriptFindings
            // Schreibweisen-Vorschlaege sind kein Fehler: kein Rot im Text.
            .filter((f) => !isHintFinding(f.kind))
            .map((f) => ({
              start: f.start,
              end: f.end,
              message:
                f.kind === "unknown-speaker"
                  ? t("tts.scriptCheck.unknownSpeaker", { name: f.name })
                  : t("tts.scriptCheck.unknownTag", { tag: f.name }),
            }))
        : undefined,
    [scriptCheckOn, scriptFindings, t],
  );
  /** Massnahmen der Befundliste. "Ueberall" ersetzt den ganzen Text des
   *  Reiters in EINEM Undo-Schritt ueber die Editor-API; ohne Editor-API
   *  (sollte nicht vorkommen) faellt es auf setState zurueck. */
  /** Befunde des aktuellen (nicht verzoegerten) Texts, nur mit Schalter an. */
  const freshFindings = (): ScriptFinding[] =>
    scriptCheckAuto
      ? checkScript(spokenText, speakers, scriptEngine).filter(
          (f) => !isHintFinding(f.kind),
        )
      : [];
  const errorCount = scriptFindings.filter(
    (f) => !isHintFinding(f.kind),
  ).length;

  const runScriptCheck = () => {
    setManualCheck(spokenText);
    const first = checkScript(spokenText, speakers, scriptEngine)[0];
    setPanelOpen(true);
    if (first) editorApiRef.current?.revealRange?.(first.start, first.end);
  };

  /** Die Befunde im AKTUELLEN Text (die angezeigte Liste haengt 120 ms
   *  hinterher) und darin die Entsprechung des angeklickten Befunds: gleiche
   *  Art, gleicher Name, naechstgelegene Stelle. Ohne diesen Abgleich
   *  entfernte "Nur diese entfernen" direkt nach einem "Alle ersetzen" die
   *  falschen Zeichen (26.09.2026, Test "replace all swaps…"). */
  const freshMatch = useCallback(
    (finding: ScriptFinding) => {
      const fresh = checkScript(spokenText, speakers, scriptEngine);
      const candidates = fresh.filter(
        (f) =>
          f.kind === finding.kind &&
          f.name.toLowerCase() === finding.name.toLowerCase(),
      );
      const target = candidates.reduce<ScriptFinding | null>(
        (best, f) =>
          !best ||
          Math.abs(f.start - finding.start) <
            Math.abs(best.start - finding.start)
            ? f
            : best,
        null,
      );
      return { fresh, target };
    },
    [spokenText, speakers, scriptEngine],
  );

  /**
   * Befunde in der Buchansicht: Sprecher-Marker sind dort unsichtbar (sie
   * stehen am Rand). Markiert wird deshalb der Text, den der Marker spricht —
   * der Block, der direkt hinter ihm beginnt.
   */
  const readerMarks = useMemo<ReaderMark[]>(() => {
    const out: ReaderMark[] = [];
    const withFind = () => {
      if (findHit) out.push({ ...findHit, find: true });
      return out;
    };
    if (!scriptCheckOn) return withFind();
    for (const f of scriptFindings) {
      if (isHintFinding(f.kind)) continue;
      const block = readerBlocks.find((b) => b.end > f.start && b.runs.length);
      const runs = block?.runs.filter((r) => !r.tag) ?? [];
      if (!runs.length) continue;
      const start = f.kind === "unknown-speaker" ? runs[0].start : f.start;
      const end = f.kind === "unknown-speaker" ? runs[runs.length - 1].end : f.end;
      out.push({
        start,
        end,
        selected:
          revealed !== null &&
          revealed.start <= f.end &&
          revealed.end >= f.start,
      });
    }
    return withFind();
  }, [scriptCheckOn, scriptFindings, readerBlocks, revealed, findHit]);

  // Begriffe (lva#185): nur im Originaltext und in der Leseansicht.
  const [termsShown, setTermsShown] = usePersistentState<"1" | "0">(
    "tts.terms.highlight",
    "1",
  );
  const [termAutoRead, setTermAutoRead] = usePersistentState<"1" | "0">(
    "tts.terms.autoRead",
    "1",
  );
  const [termPreset, setTermPreset] = usePersistentState<SearchPreset>(
    "tts.terms.search",
    "wikipedia",
    (v) => v === "wikipedia" || v === "duckduckgo" || v === "custom",
  );
  const [termCustomUrl, setTermCustomUrl] = usePersistentState<string>(
    "tts.terms.searchUrl",
    "",
  );
  const bookTerms = useBookTerms(
    activePage || null,
    text,
    tab === "original" && viewMode === "read" && termsShown === "1",
  );
  /** Offenes Erklärfenster: Fundstelle und die Stelle, an der das Vorlesen
   *  unterbrochen wurde (null, wenn nichts lief). */
  const [termOpen, setTermOpen] = useState<{
    mark: TermMark;
    resumeAt: number | null;
  } | null>(null);
  /** Läuft gerade die Erklärsitzung? State statt nur der Ref, damit der
   *  Dialog nicht zwischen Abbruch und Start der Erklärung flackert. */
  const [termSession, setTermSession] = useState(false);
  const termSpeaking = termSession && (speaking || starting);
  /** Erklärsitzung beenden: nie von `speaking` abhängig (siehe pauseSpeaking). */
  const stopExplanation = async () => {
    if (sessionTab.current !== "term") return;
    await commands.ttsCancel();
    setTermSession(false);
    setSpeakProgress(null);
    setCurrentIndex(null);
    setReadRange(null);
  };
  const speakExplanation = async (mark: TermMark) => {
    const term = bookTerms.byId.get(mark.termId);
    if (!term) return;
    setLastError(null);
    setSpeakProgress(null);
    setCurrentIndex(null);
    setCurrentSentence(null);
    setReadRange(null);
    // Eine eigene Sitzung: sie verschiebt weder die gemerkte Stelle noch
    // die Hervorhebung im Buch und liest nie im nächsten Teil weiter.
    sessionTab.current = "term";
    sessionDocId.current = null;
    sessionResumeKey.current = null;
    lastLocated.current = null;
    endReaderSession();
    partSession.current = null;
    setTermSession(true);
    const script = spokenExplanation(term, {
      fromBook: t("tts.terms.fromBook"),
      general: t("tts.terms.generalSpoken"),
      none: t("tts.terms.fromBookNone"),
    });
    // Lexikon-Kontext (Buch/Seite) muss stehen, bevor synthetisiert wird (lva#943).
    const kontextOk = await lexikonKontextAbwarten();
    const result = !kontextOk
      ? lexikonKontextFehler()
      : await commands.ttsSpeakText(
      canonicalizeTags(toSpokenScript(script)),
    );
    if (result.status === "error") setLastError(result.error);
  };
  const openTerm = async (mark: TermMark) => {
    if (!bookTerms.byId.has(mark.termId)) return;
    // Auch während des Anlaufs (Modell lädt): sonst liefe das Buch unter
    // dem Fenster los.
    const busy = speaking || starting;
    const reading = busy && sessionHere();
    const resumeAt = reading
      ? (readRangeRef.current?.start ??
        loadResumePoint(resumeKeyRef.current, spokenText) ??
        mark.start)
      : null;
    setTermOpen({ mark, resumeAt });
    if (busy) {
      partSession.current = null;
      // Erst abbrechen, dann die Erklärung starten: sonst träfe der Abbruch
      // womöglich die neue Sitzung.
      await commands.ttsCancel();
    }
    if (termAutoRead === "1") await speakExplanation(mark);
  };
  const closeTerm = () => {
    void stopExplanation();
    setTermSession(false);
    setTermOpen(null);
  };
  const continueAfterTerm = async () => {
    if (!termOpen) return;
    const at = termOpen.resumeAt ?? termOpen.mark.start;
    setTermOpen(null);
    setFollow(true);
    if (sessionTab.current === "term") await commands.ttsCancel();
    setTermSession(false);
    await speakFrom(at, false);
  };
  // Seite gewechselt oder Begriff verschwunden (neuer Lauf, Ladefehler):
  // Fenster schließen und die Erklärung anhalten, nie unsichtbar weiterlesen.
  useEffect(() => {
    if (termOpen && !bookTerms.byId.has(termOpen.mark.termId)) closeTerm();
  }, [bookTerms.byId]);
  useEffect(() => {
    if (termOpen) closeTerm();
  }, [activePage]);
  const extractTerms = async () => {
    const result = await bookTerms.extract();
    if ("error" in result) {
      toast.error(kiErrorText(result.error, t));
      return;
    }
    if (result.failed > 0)
      toast.warning(t("tts.terms.extractedPartly", { failed: result.failed }));
    else toast.success(t("tts.terms.extracted"));
  };

  const scriptActions = useMemo(
    () => ({
      reveal: (finding: ScriptFinding) => {
        const { target } = freshMatch(finding);
        const at = target ?? finding;
        editorApiRef.current?.revealRange?.(at.start, at.end);
        setRevealed({ start: at.start, end: at.end });
        setFollow(false);
        readerApiRef.current?.revealOffset(at.end);
      },
      replace: (
        finding: ScriptFinding,
        replacement: (f: ScriptFinding) => string,
        everywhere: boolean,
      ) => {
        const api = editorApiRef.current;
        const { fresh, target } = freshMatch(finding);
        if (!target) return;
        if (everywhere) {
          const next = replaceFindingEverywhere(
            spokenText,
            fresh,
            target,
            replacement,
          );
          if (next === spokenText) return;
          if (api?.replaceRange) {
            api.replaceRange(0, spokenText.length, next);
          } else if (tab === "original") {
            setText(next);
          } else if (tab === "translation") {
            korrigiereRef.current(next);
          } else {
            setSummary(next);
          }
          return;
        }
        api?.replaceRange?.(target.start, target.end, replacement(target));
      },
    }),
    [spokenText, freshMatch, tab],
  );

  /**
   * Uebersetzen — nur uebersetzen. Kein Abspielen, kein Aufnehmen.
   *
   * Das Ergebnis liegt im Zwischenspeicher des Backends, je Originaltext UND
   * Sprache. Zwischen zwei Sprachen hin und her zu wechseln kostet nach dem
   * ersten Mal nichts mehr, auch nach einem Neustart nicht.
   */
  const translateText = async () => {
    if (!text.trim() || seiteGesperrt) return;
    setLastError(null);
    if (automatRef.current.auftrag || automatRef.current.start) return;
    setTranslateWarnings([]);
    setTransformProgress(null);
    const forText = text;
    const forLang = targetLang;
    const stand = ladestand();
    // Offene Korrekturen dieser Seite erst bestätigen (lva#1256): solange ist
    // das Feld gesperrt; ohne Bestätigung startet nichts.
    const passt = (k: KorrekturSchluessel) => k.seite === stand.seite;
    if (ablage.ausstehend(passt)) {
      melde({ art: "startAngefragt" });
      const gesichert = await ablage.schreibe(passt, KORREKTUR_FRIST_MS);
      melde({ art: "startEnde" });
      // Inzwischen anderes gewählt oder ein Auftrag übernommen: nicht starten.
      if (
        !giltNoch(stand) ||
        textRef.current !== forText ||
        targetLangRef.current !== forLang ||
        automatRef.current.auftrag
      )
        return;
      if (!gesichert) {
        setLastError(t("tts.translationStatus.correctionsUnsaved"));
        return;
      }
    }
    // Der Start sperrt das Feld und entwertet jede laufende Abfrage (lva#1256).
    // Seine Kennung steht vor dem Aufruf fest.
    const jobId = neueStartKennung();
    const start: OffenerStart = {
      jobId,
      original: forText,
      lang: forLang,
      seite: stand.seite,
      erwartet: null,
    };
    merkeStart(start);
    const nr = beginneAuftrag(stand, forText, forLang, true, jobId);
    window.setTimeout(() => bestaetigeAuftrag(nr), KENNUNG_NACH_MS);
    let ergebnis: Ergebnis;
    try {
      // Erst die Startabsicht festhalten, dann starten (lva#1256). Die
      // Seitenmarken bleiben im Text; das Backend maskiert sie selbst.
      const absicht = await beantrageStart(start);
      const result = absicht.ok
        ? await commands.ttsTranslate(forText, forLang, stand.seite, jobId)
        : ({ status: "error", error: absicht.fehler } as const);
      // Die Rückgabe des Kerns schließt genau diese Kennung ab.
      erledigeStart(jobId);
      ergebnis =
        result.status === "ok"
          ? { ok: true, daten: result.data }
          : { ok: false, fehler: startFehler(result.error) };
    } catch (e) {
      // Auch ein geworfenes `Error` (Aufruf gescheitert) führt in den Abschluss;
      // der Auftragsstand wird dort erst erfragt. Ob der Start angekommen ist,
      // ist offen: die Kennung widerrufen, damit er nicht mehr spät beginnt.
      await mitFrist(
        commands.ttsTranslateRevoke(stand.seite, forText, forLang, jobId),
        WACHE_ABFRAGE_FRIST_MS,
      ).catch(() => undefined);
      await mitFrist(
        commands.ttsTransformCancel("translation", jobId),
        WACHE_ABFRAGE_FRIST_MS,
      ).catch(() => undefined);
      ergebnis = {
        ok: false,
        fehler: e instanceof Error ? e.message : String(e),
        unbestaetigt: true,
      };
    }
    schliesseAuftragAbRef.current(nr, ergebnis);
  };

  const piperAutoLanguage = getSetting("tts_piper_auto_language") ?? true;
  useEffect(() => {
    if (!voiceValue.startsWith("piper:") || !piperAutoLanguage) {
      setPiperReader(null);
      return;
    }
    let alive = true;
    const timer = window.setTimeout(() => {
      void commands
        .ttsPiperVoiceForText(spokenText)
        .then((id) => alive && setPiperReader(id))
        .catch(() => alive && setPiperReader(null));
    }, 400);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [voiceValue, piperAutoLanguage, spokenText]);
  const piperReaderVoice = piperReader
    ? piperVoices.find((v) => v.id === piperReader)
    : undefined;

  // Korrekturen an der Übersetzung bleiben (lva#1249): vorgemerkt wird nur in
  // `korrigiere`, unter dem Schlüssel des Feldes (Seite, Original, Sprache). Die
  // Warteschlange schreibt nach kurzer Ruhe, je Schlüssel nacheinander, und
  // wiederholt bei Fehlern.
  // Ansicht verlassen: Vorgemerktes sofort schreiben.
  useEffect(() => () => ablage.jetzt(), []);

  // Wird die Übersetzung nach dem Anbieten bearbeitet, entfällt das Angebot: ein
  // späterer Klick überschriebe sonst die neue Korrektur.
  useEffect(() => {
    if (fruehere && (translation ?? "") !== fruehere.vorher) setFruehere(null);
  }, [translation, fruehere]);

  /** Frühere Übersetzung übernehmen (lva#1249): eine Nutzeränderung wie jede
   *  andere, abgelegt über dieselbe Warteschlange; so überschreibt ein später
   *  ankommendes Ablegen nie eine inzwischen getippte Korrektur. */
  const fruehereUebernehmen = () => {
    const f = fruehere;
    if (!f || !f.stand.seite) return;
    setFruehere(null);
    if (
      !giltNoch(f.stand) ||
      textRef.current !== f.text ||
      translationRef.current !== f.vorher ||
      translationFor.current !== translationKey(f.text, f.lang)
    ) {
      toast(t("tts.pageChangedMeanwhile"));
      return;
    }
    if (!korrigiere(f.translation, f.gen)) {
      toast(t("tts.pageChangedMeanwhile"));
      return;
    }
    addTranslatedLang(f.lang);
  };

  const swapKey = `lva.ui.speakerSwap.${activePage ?? ""}.${targetLang}`;
  /** Fenster "Sprecher tauschen" mit Vorbelegung (gemerkt je Seite und Sprache). */
  /** Generation der Freigabe, zu der das offene Fenster gehört (lva#1256). */
  const swapGen = useRef<number | null>(null);
  /** Zählt die Stimmenabfragen: nur die neueste öffnet oder füllt das Fenster. */
  const swapAnfrage = useRef(0);
  const openSpeakerSwap = async (source: string = translation ?? "") => {
    // Generation und Anfragenummer beim SENDEN merken: eine überholte Antwort
    // bringt weder Vorschläge noch ihre Generation ein (lva#1256).
    const gen = automatRef.current.gen;
    const anfrage = ++swapAnfrage.current;
    let voices: LangVoice[];
    if (engineCaps.kind === "provider") {
      // Liest ein Anbieter vor, sind die Sprecher SEINE Stimmen (mit Sprache und
      // Geschlecht), nicht die aufgenommenen Fish-Stimmen.
      const listed = await commands.ttsProviderSpeakers().catch(() => null);
      voices = providerSpeakerRefs(
        listed?.status === "ok" && Array.isArray(listed.data)
          ? listed.data
          : [],
      ).map((voice) => ({ ...voice, language: voice.language ?? "" }));
    } else {
      const infos = await commands.ttsListVoiceInfos().catch(() => []);
      voices = infos.map((info) => ({
        id: info.id,
        displayName: info.meta.display_name,
        color: voiceColor(info.meta.color),
        language: info.meta.language ?? "",
      }));
    }
    if (anfrage !== swapAnfrage.current || gen !== automatRef.current.gen) return;
    swapGen.current = gen;
    setLangVoices(voices);
    const sources = speakersInText(source, voices);
    if (sources.length === 0) {
      toast.info(t("tts.speakerSwap.none"));
      return;
    }
    let stored: Record<string, string> = {};
    try {
      stored = JSON.parse(localStorage.getItem(swapKey) ?? "{}");
    } catch {
      stored = {};
    }
    const suggested = suggestSwap(sources, voices, targetLangCode(targetLang));
    const initial: Record<string, string> = {};
    for (const s of sources) {
      const keep = stored[s.id];
      initial[s.id] =
        keep && voices.some((v) => v.id === keep) ? keep : suggested[s.id];
    }
    setSwapInitial(initial);
    setSwapOpen(true);
  };

  const openSpeakerSwapRef = useRef(openSpeakerSwap);
  openSpeakerSwapRef.current = openSpeakerSwap;
  const speakersInTextRef = useRef((wert: string) => wert.length < 0);
  speakersInTextRef.current = (wert: string) =>
    speakersInText(wert, speakers).length > 0;

  const applySpeakerSwap = (mapping: Record<string, string>) => {
    try {
      localStorage.setItem(swapKey, JSON.stringify(mapping));
    } catch {
      /* gemerkt wird nur zur Bequemlichkeit */
    }
    if (
      !korrigiere(
        applySwap(translationRef.current, mapping, langVoices),
        swapGen.current ?? -1,
      )
    )
      toast(t("tts.pageChangedMeanwhile"));
    // Welche Stimme liest, bleibt die Wahl des Nutzers im Stimmen-Menü; bei
    // "Skript mit Sprechern" gelten die getauschten Marken, sonst liest die
    // gewählte Stimme alles.
  };

  /**
   * T4 Auto-Tagging: Tags wirklich in den Text übernehmen (Annehmen, einzeln
   * oder "Alle annehmen") — mit Undo-Toast, der den Vortext wiederherstellt.
   * Reines Verwerfen ruft das NICHT auf (der Text ändert sich dabei nicht).
   * Zieht `tagSuggestionsSourceText` auf den neuen Text nach — die noch
   * offenen (nachgezogenen) Vorschläge gelten jetzt gegen DIESEN Text.
   */
  const applyAutoTagText = (
    nextText: string,
    previousText: string,
    count: number,
  ) => {
    setText(nextText);
    setTagSuggestionsSourceText(nextText);
    toast(t("tts.autotag.appliedToast", { count }), {
      action: {
        label: t("tts.autotag.undo"),
        onClick: rueckgaengig(previousText, nextText),
      },
    });
  };

  /**
   * An `TtsChipEditor.onResolveSuggestion` gereicht: Annehmen/Verwerfen EINES
   * Vorschlags aus dessen Popover (Check/X-Buttons). Review-Befund 2: wurde
   * der Text seit der letzten Anwendung editiert (`tagSuggestionsSourceText`
   * weicht ab), würde Annehmen blind an einem möglicherweise falschen Offset
   * splicen — dann wird der betroffene Vorschlag stattdessen verworfen.
   * Verwerfen selbst ist davon nie betroffen: es ändert den Text nicht.
   */
  const resolveTagSuggestion = (id: string, accept: boolean) => {
    if (
      accept &&
      tagSuggestionsSourceText !== null &&
      text !== tagSuggestionsSourceText
    ) {
      setTagSuggestions((prev) => prev.filter((s) => s.id !== id));
      toast.info(t("tts.autotag.staleSuggestionsDiscarded"));
      return;
    }
    const outcome = resolveSuggestion(
      text,
      tagSuggestions,
      id,
      accept,
      tagLang,
    );
    setTagSuggestions(outcome.suggestions);
    if (outcome.inserted) {
      applyAutoTagText(outcome.text, text, 1);
    }
  };

  /** An `AutoTagBar.onSuggestionsChange` gereicht — hält Vorschlagsliste und
   *  ihren Referenztext (`tagSuggestionsSourceText`) synchron. */
  const changeTagSuggestions = (
    next: ChipEditorSuggestion[],
    sourceText: string | null,
  ) => {
    setTagSuggestions(next);
    setTagSuggestionsSourceText(sourceText);
  };

  /**
   * Diktieren — nur diktieren. Der erkannte Text landet im Feld; was damit
   * geschieht, entscheidet danach der Nutzer.
   */
  /** Geladener Stand, auf dem das laufende Diktat begann (lva#1250). */
  const diktatStand = useRef<Ladestand | null>(null);
  const toggleDictation = async () => {
    setLastError(null);
    if (dictating) {
      setDictating(false);
      const stand = diktatStand.current;
      diktatStand.current = null;
      const result = await commands.ttsDictateStop();
      if (result.status === "error") {
        setLastError(result.error);
        return;
      }
      // Inzwischen eine andere oder noch keine lesbare Seite geladen (lva#1250):
      // das Diktat bekommt eine eigene Seite, statt verloren zu gehen oder auf
      // der falschen Seite zu landen.
      if (!stand || !giltNoch(stand)) {
        const created = await createPageWithText(
          documentTitle(result.data, ""),
          result.data,
        );
        if (!created) setLastError(t("tts.add.pageFailed"));
        return;
      }
      // An den vorhandenen Text anhaengen statt ihn zu ersetzen: Diktieren
      // ist Weiterschreiben, nicht Neuanfangen. Der aktuelle Text, nicht der
      // beim Start eingefangene (inzwischen kann getippt worden sein).
      const vorher = textRef.current.trim();
      setTab("original");
      setText(vorher ? `${vorher}\n\n${result.data}` : result.data);
      return;
    }
    const stand = ladestand();
    const result = await commands.ttsDictateStart();
    if (result.status === "error") {
      setLastError(result.error);
      return;
    }
    diktatStand.current = stand;
    setDictating(true);
  };

  const textNowRef = useRef(text);
  textNowRef.current = text;

  /** Buch-Ordner (lva#365 P1b): Seite öffnen, schmal weiter in den Reader. */
  const openFolderPage = (id: string) => {
    setActivePage(id);
    setMobileLevel("reader");
  };
  /** Weiterlesen: zuletzt gelesene Fassung des Buchs, sonst die Hauptfassung. */
  const continueBook = () => {
    const book = readerFolders.book;
    if (!book) return;
    const wanted = readingEdition(book)?.text?.page_id;
    const target =
      wanted && pageIdSet.has(wanted) ? wanted : folderPageIds[0];
    if (target) openFolderPage(target);
  };
  /** KI-Dokument aus dem Buch-Ordner: Seite öffnen, Reiter „summary“, Dokument wählen. */
  const openBookKiDoc = (page: string, doc: string) => {
    setMobileLevel("reader");
    if (page === activePageRef.current && pageLoaded.current) {
      openKiDocument(doc);
      return;
    }
    libraryKiDoc.current = { page, doc, play: false };
    setActivePage(page);
  };

  /** Dokument als Originaltext laden (txt/md/pdf/docx/epub). */
  const loadDocument = async (dropped?: string) => {
    // Abgelegt per Drag & Drop (lva#152) oder über den Dateidialog.
    const picked =
      dropped ??
      (await open({
        multiple: false,
        filters: [
          { name: "Dokumente", extensions: ["txt", "md", "pdf", "docx", "epub"] },
        ],
      }));
    if (typeof picked !== "string") return;
    setLastError(null);
    setLoadingSource(true);
    const pageAtStart = activePage;
    const standAtStart = ladestand();
    const result = await commands.ttsExtractDocument(picked);
    setLoadingSource(false);
    if (result.status === "error") {
      setLastError(result.error);
      return;
    }
    const title = documentTitle(result.data, picked);
    // Buch hinzufügen (lva#152): steht auf der Seite schon Text, bekommt das
    // Buch eine eigene neue Seite – nichts wird überschrieben.
    // Erst nach dem Laden prüfen: wer währenddessen tippt, verliert nichts.
    if (
      textNowRef.current.trim() ||
      activePageRef.current !== pageAtStart ||
      !giltNoch(standAtStart)
    ) {
      const created = await createPageWithText(title, result.data);
      if (!created) setLastError(t("tts.add.pageFailed"));
      return;
    }
    setTab("original");
    setText(result.data);
    // Auf einer leeren Seite heißt die Seite wie das Buch (lva#149), aber
    // nur, wenn der Nutzer während des Ladens nicht die Seite gewechselt hat.
    if (pageAtStart && activePageRef.current === pageAtStart && title) {
      void commands
        .pagesRename(pageAtStart, title)
        .then(() => reloadPages());
    }
    openModeRef.current?.(result.data);
  };

  /** Bestätigte ISBN-Daten in die Titelei schreiben, Seite umbenennen. */
  const applyIsbnBook = (found: IsbnBook) => {
    const previousText = text;
    const next = applyBookTitle(text, found);
    if (next === previousText) return;
    const stand = ladestand();
    setText(next);
    const page = activePage;
    const oldTitle = pages.find((p) => p.id === page)?.title;
    if (page) {
      const title = found.title.replace(/\s+/g, " ").trim().slice(0, 120);
      void commands.pagesRename(page, title).then(() => reloadPages());
    }
    toast(t("tts.isbn.applied", { title: found.title }), {
      action: {
        label: t("tts.autotag.undo"),
        onClick: () => {
          // Nur auf derselben Seite: sonst landete der alte Text per
          // Autosave auf der jetzt offenen Seite.
          if (
            activePageRef.current !== page ||
            !giltNoch(stand) ||
            textRef.current !== next
          ) {
            toast(t("tts.pageChangedMeanwhile"));
            return;
          }
          setText(previousText);
          if (page && oldTitle)
            void commands.pagesRename(page, oldTitle).then(() => reloadPages());
        },
      },
    });
  };

  /** Artikel hinter einer URL als Originaltext laden. */
  const loadUrl = async () => {
    if (!sourceUrl.trim()) return;
    setLastError(null);
    setLoadingSource(true);
    const stand = ladestand();
    const result = await commands.ttsExtractUrl(sourceUrl.trim());
    setLoadingSource(false);
    if (result.status === "error") {
      setLastError(result.error);
      return;
    }
    // Inzwischen eine andere Seite geladen (lva#1250): den Artikel nicht dort
    // einsetzen, sondern als eigene Seite anlegen.
    if (!giltNoch(stand)) {
      const created = await createPageWithText(
        documentTitle(result.data, sourceUrl.trim()),
        result.data,
      );
      if (!created) setLastError(t("tts.add.pageFailed"));
      return;
    }
    setTab("original");
    setText(result.data);
    openModeRef.current?.(result.data);
  };

  /** Beliebige Datei in den Projektordner der Seite kopieren — Kontext, der
   *  nicht in das Textfeld gehoert (Audio, PDF-Original, Notizen). */
  const addFileToProject = async () => {
    if (!activePage) return;
    const picked = await open({ multiple: false });
    if (typeof picked !== "string") return;
    setLastError(null);
    const result = await commands.pageFileAdd(activePage, picked);
    if (result.status === "error") {
      setLastError(result.error);
      return;
    }
    window.dispatchEvent(new CustomEvent("lv-files-changed"));
  };

  /**
   * Text aufbereiten (lva#783): Regeln ohne KI, dann Seitenzahlen, Kopf-/
   * Fußzeilen, Trennungen und harte Umbrüche raus (KI), zuletzt Rechtschreibung
   * und Grammatik (KI). Welche Schritte laufen, wählt der Dialog. Der alte
   * Text bleibt hinter „Rückgängig“ im Toast.
   */
  const [prepOpen, setPrepOpen] = useState(false);
  const [prepStep, setPrepStep] = useState<PrepStep | null>(null);
  const prepRun = useRef(0);
  const cancelPrep = () => {
    prepRun.current += 1;
    setPrepStep(null);
    setTidying(false);
    // Laufgebunden: das Backend schickt danach keinen Block mehr hinaus.
    void commands.ttsPrepCancel().catch(() => {});
  };
  const tidyText = async (steps: PrepStep[], key: string) => {
    if (!text.trim() || tidying || speeching) return;
    setLastError(null);
    setTidying(true);
    const run = ++prepRun.current;
    const previousText = text;
    const laufStand = ladestand();
    const unwrap = (r: { status: "ok"; data: string } | { status: "error"; error: string }) => {
      if (r.status === "error") throw new Error(r.error);
      return r.data ?? "";
    };
    let result: PrepResult;
    try {
      const backendRun = steps.some((s) => s !== "rules")
        ? await commands.ttsPrepBegin()
        : 0;
      if (prepRun.current !== run) {
        // Während des Starts abgebrochen: den eben begonnenen Lauf im
        // Backend sofort beenden, nichts geht hinaus.
        if (backendRun) void commands.ttsPrepCancel().catch(() => {});
        return;
      }
      // Seitenmarken nimmt nur die KI-Aufbereitung heraus (das Modell hielte
      // sie nicht sicher); Regeln und Korrektur lassen sie stehen.
      // Quelle vor dem Entfernen der Seitenmarken bestimmen: sonst erkennt das
      // Backend ein Buch nicht mehr und liesse Ganztext-Umschreiben zu.
      // Gehört die Seite zu einem Buch, ist sie ein Buch, auch ohne Seitenmarken.
      const quelle =
        lexikonBuch || stripPageMarks(text) !== text ? "buch" : null;
      const input = steps.includes("layout") ? stripPageMarks(text) : text;
      result = await prepareText(input, steps, {
        cancelled: () => prepRun.current !== run,
        onStep: (step) => {
          if (prepRun.current === run) setPrepStep(step);
        },
        tidy: async (input) =>
          unwrap(await commands.ttsPrepTidy(input, key, backendRun, quelle)),
        grammar: async (prompt) =>
          unwrap(await commands.ttsPrepSpelling(prompt, key, backendRun)),
      });
    } catch (e) {
      if (prepRun.current !== run) return;
      setPrepStep(null);
      setTidying(false);
      const message = e instanceof Error ? e.message : String(e);
      if (!/abgebrochen|cancel/i.test(message)) setLastError(message);
      return;
    }
    if (prepRun.current !== run) return;
    setPrepStep(null);
    setTidying(false);
    setPrepOpen(false);
    // Während des Laufs weitergeschrieben oder die Seite gewechselt: nichts
    // überschreiben.
    if (
      textRef.current !== previousText ||
      !giltNoch(laufStand)
    ) {
      setLastError(t("tts.speechStale"));
      return;
    }
    if (result.changed.length === 0) {
      toast(t("tts.prep.nothing"));
      return;
    }
    setTab("original");
    setText(result.text);
    toast(t("tts.tidyDone"), {
      action: {
        label: t("tts.tidyUndo"),
        onClick: rueckgaengig(previousText, result.text),
      },
    });
  };

  /**
   * Sprechfassung: die KI setzt Satzzeichen, teilt Schachtelsätze und schreibt
   * Zahlen aus, damit eine Stimme ohne Betonungs-Steuerung (Phonon, Piper)
   * richtig betont. Wie „Text aufbereiten“: ersetzt den Text, mit Rückgängig.
   */
  const speechText = async () => {
    if (!text.trim() || speeching || tidying) return;
    setLastError(null);
    setSpeeching(true);
    const previousText = text;
    const laufStand = ladestand();
    let result: Awaited<ReturnType<typeof commands.ttsSpeechText>>;
    try {
      result = await commands.ttsSpeechText(stripPageMarks(text));
    } catch (e) {
      setLastError(String(e));
      return;
    } finally {
      setSpeeching(false);
    }
    if (result.status === "error") {
      setLastError(result.error);
      return;
    }
    // Während des Laufs weitergeschrieben oder die Seite gewechselt: nichts
    // überschreiben.
    if (
      textRef.current !== previousText ||
      !giltNoch(laufStand)
    ) {
      setLastError(t("tts.speechStale"));
      return;
    }
    setTab("original");
    setText(result.data);
    toast(t("tts.speechDone"), {
      action: {
        label: t("tts.tidyUndo"),
        onClick: rueckgaengig(previousText, result.data),
      },
    });
  };

  /**
   * Zusammenfassen — immer das ORIGINAL, nie die Uebersetzung. Das Ergebnis
   * liegt im dritten Reiter; das Original bleibt unangetastet, abspielen
   * kann man beides.
   */
  const summarize = () => {
    if (!text.trim() || seiteGesperrt) return;
    // Markierung im Original als Quelle anbieten, wenn sie sich eindeutig
    // im Text wiederfindet (Reader zeigt den Text ohne Auszeichnungen).
    const picked = window.getSelection()?.toString().trim() ?? "";
    const at =
      tab === "original" && picked.length >= 20 ? text.indexOf(picked) : -1;
    setKiSelection(
      at >= 0 && text.indexOf(picked, at + 1) < 0
        ? { start: at, end: at + picked.length }
        : null,
    );
    setKiDialogOpen(true);
  };

  const showVramHint =
    starting && (startingSeconds >= 120 || status?.message === "vram");

  // Stimme und Werkzeuge: rechts in der Spalte oder, ist sie ausgeblendet,
  // in der Spielerleiste (Variante A, Codex 01.11.). Gerendert wird jeweils
  // nur an einer Stelle.
  // `compact`: in der Spielerleiste nur der Dropdown-Knopf (Symbol + Pfeil),
  // der Name steht im Tooltip und in der offenen Liste (Patrick 01.11.).
  const voiceLabel =
    voiceOptions.find((option) => option.value === voiceValue)?.label ?? "";
  // Kein Hover-Hinweis mehr an der Stimmenauswahl (Patrick 01.11.: die Blase
  // verdeckte beim Scrollen die Liste); der Hinweis bleibt als Beschreibung
  // des Felds für Screenreader.
  const openVoiceSettings = () => {
    window.localStorage.setItem("lva.ui.settings.tab", "output");
    window.dispatchEvent(
      new CustomEvent("lv-navigate", { detail: { section: "settings" } }),
    );
  };
  const pickVoice = (value: string) => {
    applyVoiceValue(value);
    rememberVoice(value);
    markVoiceChosen(voiceKey);
    setTabVoices((current) => ({ ...current, [voiceKey]: value }));
  };
  const voiceSample = (value: string, label: string) => {
    const sample = sampleOf(value);
    if (sample)
      return (
        <SamplePlayButton
          inline
          separate
          path={sample.path}
          name={sample.name}
          testId={`voice-sample-${value}`}
        />
      );
    const target = tryOf(value);
    return target ? (
      <VoiceTryButton
        separate
        target={target}
        name={label}
        testId={`voice-sample-${value}`}
      />
    ) : null;
  };
  const voicePickerOf = (
    compact = false,
    /** Leseleiste: eigene Liste statt Auswahlfeld, nach der Wahl schließen. */
    popover?: { onPicked: () => void },
  ) =>
    popover ? (
      <ReaderVoiceList
        groups={groupVoices(
          shownVoiceOptions.filter((o) => o.value !== VOICE_MANAGE),
          voiceLanguageOf,
          langName,
          t("tts.voices.fishGroup"),
        )}
        value={voiceValue}
        label={t("tts.voices.title")}
        header={
          voiceFilterChips || voiceScopeRow ? (
            <>
              {voiceFilterChips}
              {voiceScopeRow}
            </>
          ) : undefined
        }
        sample={(option) => voiceSample(option.value, option.label)}
        manageLabel={t("tts.voices.manage")}
        onManage={openVoiceSettings}
        onPick={(value) => {
          pickVoice(value);
          popover.onPicked();
        }}
      />
    ) : (
        <div
          className="w-full"
          role="group"
          aria-label={t("tts.voices.title")}
          aria-describedby="voice-mode-hint"
          data-testid="voice-select"
          onContextMenu={(event) =>
            voiceMenu.open(event, [
              {
                id: "replace",
                label: t("tts.replaceSpeaker.voiceMenu"),
                icon: Replace,
                testId: "voice-menu-replace",
                disabled: speakers.length < 2,
                onSelect: () => setReplaceSpeaker({}),
              },
              // Anbieter-Einstellungen: früher als Dauertext unter der
              // Stimme, jetzt im Menü (Stimme sitzt in der Fußleiste).
              ...(providerEngineId
                ? [
                    {
                      id: "provider",
                      label: t("tts.providers.dropdown.open"),
                      icon: Plug,
                      testId: "voice-provider-open",
                      onSelect: () => openVoiceManager("providers"),
                    },
                  ]
                : []),
              {
                id: "manage",
                label: t("tts.voices.manage"),
                icon: Settings,
                testId: "voice-menu-manage",
                onSelect: () => {
                  window.localStorage.setItem(
                    "lva.ui.settings.tab",
                    "output",
                  );
                  window.dispatchEvent(
                    new CustomEvent("lv-navigate", {
                      detail: { section: "settings" },
                    }),
                  );
                },
              },
            ])
          }
        >
          {/* Kennwert statt leerem Text fuer die Standardstimme:
            "" gilt der Select-Komponente als "nichts gewaehlt" und
            zeigte den Platzhalter "Select…" statt des Namens.
            Piper-Stimmen stehen in derselben Liste (Wert
            "piper:<id>"): wer eine waehlt, schaltet damit die
            Engine um — die Engine-Einstellung im Reiter Vorlesen
            bleibt als zweiter Weg bestehen. */}
          <Select
            menuPortal
            compactMenuWidth={compact ? 340 : undefined}
            ariaLabel={compact ? `${t("tts.voices.title")}: ${voiceLabel}` : undefined}
            value={voiceValue}
            options={shownVoiceOptions}
            menuScrollKey={
              // „Passend“ hängt an der Textsprache, die anderen Filter nicht.
              voiceLangFilter === "auto"
                ? `tts-voice:auto:${contentLang ?? ""}`
                : `tts-voice:${voiceLangFilter}`
            }
            menuHeader={
              voiceFilterChips || voiceScopeRow ? (
                <>
                  {voiceFilterChips}
                  {voiceScopeRow}
                </>
              ) : undefined
            }
            formatOptionLabel={(option, context) => {
              if (compact && context === "value")
                return (
                  <span
                    className="flex items-center"
                    title={`${t("tts.voices.title")}: ${option.label}`}
                    data-testid="voice-compact"
                  >
                    {/* Sprechende Person statt Mikrofon (Patrick 06.11.2026):
                        das Mikrofon steht rechts für die Aufnahme. */}
                    <Speech width={16} height={16} aria-hidden="true" />
                    {/* Sprache der Stimme als Kürzel am Knopf (Codex zu
                        #199): englisches Buch, englische Stimme sichtbar. */}
                    {voiceLanguageOf(option.value) && (
                      <span
                        aria-hidden="true"
                        className="ms-1 text-[11px] font-semibold uppercase tabular-nums"
                        data-testid="voice-compact-lang"
                      >
                        {voiceLanguageOf(option.value)}
                      </span>
                    )}
                    <span className="sr-only">{option.label}</span>
                  </span>
                );
              const sample =
                context === "menu"
                  ? sampleOf(option.value)
                  : undefined;
              const target =
                context === "menu" && !sample
                  ? tryOf(option.value)
                  : undefined;
              if (!sample && !target) return option.label;
              return (
                <span className="flex items-center gap-2">
                  <span className="min-w-0 flex-1 break-words">
                    {option.label}
                  </span>
                  {sample ? (
                    <SamplePlayButton
                      inline
                      path={sample.path}
                      name={sample.name}
                      testId={`voice-sample-${option.value}`}
                    />
                  ) : (
                    target && (
                      <VoiceTryButton
                        target={target}
                        name={option.label}
                        testId={`voice-sample-${option.value}`}
                      />
                    )
                  )}
                </span>
              );
            }}
            onChange={(value) => {
              if (!value) return;
              if (value === "@manage") {
                window.localStorage.setItem(
                  "lva.ui.settings.tab",
                  "output",
                );
                window.dispatchEvent(
                  new CustomEvent("lv-navigate", {
                    detail: { section: "settings" },
                  }),
                );
                return;
              }
              pickVoice(value);
            }}
            isClearable={false}
          />
          <p
            id="voice-mode-hint"
            className="sr-only"
            data-testid="voice-mode-hint"
          >
            {scriptMode
              ? t("tts.voices.scriptVoicesHint")
              : t("tts.voices.singleVoiceHint")}
          </p>
        </div>
  );
  // Hinweise zur Stimme (fehlt die Einrichtung, Piper liest automatisch)
  // bleiben in der rechten Spalte; die Wahl selbst steht in der Fußleiste.
  const voiceHints = (
    <div className="min-w-0 flex-1" data-testid="voice-hints">
          {selectedVoiceNotSetUp && (
            <div
              role="status"
              data-testid="voice-setup-hint"
              className="mt-1 text-xs text-amber-700 dark:text-amber-400"
            >
              <p>
                {noVoiceSetUp
                  ? t("tts.voices.noEngineHint")
                  : t("tts.voices.notSetUpHint")}
              </p>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                data-testid="voice-setup-button"
                onClick={() => openModelsArea("voices")}
              >
                {t("tts.voices.setUp")}
              </Button>
            </div>
          )}
          {piperReaderVoice && (
            <p
              className="mt-1 flex flex-wrap items-center gap-x-2 text-xs text-text/70"
              data-testid="piper-reader-hint"
            >
              <span>
                {t("tts.voices.autoLanguageReads", {
                  name: piperVoiceLabel(piperReaderVoice),
                })}
              </span>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={() =>
                  void updateSetting("tts_piper_auto_language", false)
                }
                data-testid="piper-auto-language-off"
              >
                {t("tts.voices.autoLanguageOff")}
              </Button>
            </p>
          )}
    </div>
  );
  // Die Stimme gehört zu den Modellen des Moduls und steht deshalb immer an
  // derselben Stelle: links unten in der Fußleiste (Patrick 02.11.).
  // Nur solange Vorlesen offen ist: die Seite bleibt hinter anderen Modulen
  // eingehängt (KeepAlive) und hängte die Stimme sonst in deren Fußleiste.
  const fussPlatz = useFussleisteStore((st) => st.modulPlatz);
  const voiceInFooter =
    fussPlatz && sectionActive
      ? createPortal(
          <span className="lv-fuss-stimme" data-testid="fuss-stimme">
            {voicePickerOf(true)}
          </span>,
          fussPlatz,
        )
      : null;
  // Fenster „Sprache“ der Wiedergabeleiste (lva#781): Original und fertige
  // Übersetzungen wählen, Buchfassung wechseln, neu übersetzen.
  const languageName = (lang: string) =>
    TTS_TARGET_LANGS.find((l) => l.value === lang)?.label ?? lang;
  // Live-Übersetzung beim Lesen des Originals (lva#782 A2a, Patrick
  // 26.11.2026: „wie in der iOS-App“): nur Arbeitsspeicher, lokales Modell.
  const liveOn = liveLang !== null && tab === "original" && !!activePage;
  const liveOffset = readRange?.start ?? resumeAt ?? 0;
  const live = useReaderLive({
    pageId: liveOn ? activePage : null,
    text: liveOn ? spokenText : "",
    target: liveOn ? liveLang : null,
    offset: liveOffset,
    rate: getSetting("tts_speed") ?? 1.0,
  });
  const liveLangs = LIVE_LANGS.filter((code) => code !== pageLang);
  const languageMenu = (close: () => void) => (
    <div
      className="reader-popover__scroll grid gap-0.5"
      data-testid="reader-language-menu"
    >
      <div className="reader-popover__head">{t("tts.reader.languageRead")}</div>
      <button
        type="button"
        aria-pressed={tab === "original"}
        className="reader-popover__item"
        onClick={() => setTab("original")}
        data-testid="reader-language-original"
      >
        {t("tts.reader.languageOriginal")}
      </button>
      {translatedLangs.map((lang) => {
        const active = tab === "translation" && lang === targetLang;
        return (
          <button
            key={lang}
            type="button"
            aria-pressed={active}
            className="reader-popover__item"
            onClick={() => {
              void updateSetting("tts_translate_lang", lang);
              setTab("translation");
            }}
            data-testid={`reader-language-${lang}`}
          >
            {languageName(lang)}
          </button>
        );
      })}
      {tab === "original" && activePage && (
        <>
          <div className="reader-popover__head" id="reader-live-head">
            {t("tts.reader.live.menuHead")}
          </div>
          <div
            role="group"
            aria-labelledby="reader-live-head"
            className="grid grid-cols-2 gap-0.5"
            data-testid="reader-live-langs"
          >
            {liveLangs.map((code) => (
              <button
                key={code}
                type="button"
                aria-pressed={liveLang === code}
                className="reader-popover__item"
                onClick={() => {
                  setLiveLang(liveLang === code ? null : code);
                  close();
                }}
                data-testid={`reader-live-${code}`}
              >
                {liveLangName(code, uiLang)}
              </button>
            ))}
          </div>
        </>
      )}
      {tab === "original" && activePage && (
        <div className="px-2 py-1">
          <ReaderLanguage
            page={activePage}
            text={spokenText}
            getOffset={() =>
              readRangeRef.current?.start ??
              loadResumePoint(`${activePage}:original`, spokenText) ??
              0
            }
            onOpen={setActivePage}
          />
        </div>
      )}
      <button
        type="button"
        className="reader-popover__item"
        disabled={translating || !text.trim()}
        onClick={() => void translateText()}
        data-testid="reader-language-translate"
      >
        {translating
          ? t("tts.reader.languageTranslating")
          : t("tts.reader.languageTranslate", {
              lang: languageName(targetLang),
            })}
      </button>
    </div>
  );
  const readAloudActions = (compact: boolean) => (
      <ReadAloudActions
        compact={compact}
        tab={tab}
        hasText={!seiteGesperrt && text.trim().length > 0}
        hasSpokenText={sprechbar && spokenText.trim().length > 0}
        onLoadDocument={() => void loadDocument()}
        onLoadUrl={() => setUrlDialogOpen(true)}
        onAddProjectFile={() => void addFileToProject()}
        dictating={dictating}
        onToggleDictation={toggleDictation}
        saving={saving}
        onSave={saveSpokenAudio}
        exportProgress={exportProgress}
        exportEta={exportEta}
        formatEta={formatEta}
        onCancelExport={cancelExport}
        prewarm={prewarm}
        onPrewarm={() => void startPrewarm()}
        onCancelPrewarm={() => void commands.ttsPrewarmCancel()}
        sentenceCounter={sentenceCounter}
        onOpenWorkshop={() => setWorkshopOpen(true)}
        onExport={() => void openExport()}
        tidying={tidying}
        onTidy={() => setPrepOpen(true)}
        speeching={speeching}
        onSpeech={() => setSpeechConfirmOpen(true)}
        onPronunciation={lexikonOeffnen}
        errorCount={errorCount}
        onCheckScript={runScriptCheck}
        autoTagBlockedReason={
          // Mit Tempo-Tags (Phonon) setzt die KI Pausen und Tempo: das wirkt.
          pausesOnly && !engineCaps.paceTags
            ? t("tts.autotag.noStyleTags", {
                engine: engineCaps.providerLabel ?? "",
              })
            : undefined
        }
        autoTag={{
          text,
          inhalt: `${textSeite.current ?? ""}#${ladeNr.current}`,
          suggestions: tagSuggestions,
          sourceText: tagSuggestionsSourceText,
          onSuggestionsChange: changeTagSuggestions,
          onApplyText: applyAutoTagText,
          options:
            autoTagOptions ??
            (getSetting("tts_autotag_last") as AutoTagOptions | null) ??
            defaultAutoTagOptions(),
          onOptionsChange: setAutoTagOptions,
          uiLang,
        }}
        targetLang={targetLang}
        onTargetLangChange={(value) =>
          void updateSetting("tts_translate_lang", value)
        }
        translating={translating}
        onTranslate={translateText}
        summarizing={kiDocs.busy}
        onSummarize={summarize}
        transformProgress={transformProgress}
        translatePartial={translatePartial}
        translateWarnings={translateWarnings}
        waitingForTranslation={waitingForTranslation}
        onResumeTranslate={() => void translateText()}
        cancelElsewhere={translating && fremderAuftrag}
        cancelHidden={translating && !fremderAuftrag && !kennungHier}
        onCancelTransform={(kind) => {
          if (kind === "summary") {
            void commands.ttsTransformCancel(kind, null);
            return;
          }
          const jobId = abbruchKennung();
          const eigenId = laufenderAuftrag()?.jobId;
          if (jobId)
            void sendeAbbruch(jobId, eigenId ? offenerStart(eigenId) : null);
        }}
        onSwapSpeakers={() => void openSpeakerSwap()}
      />
  );

  // lva#365: Inhaltsverzeichnis rechts; ist die rechte Spalte eingeklappt
  // oder vom Buch-Gespräch belegt, steht es wie bisher links unter der Liste.
  // Lädt die Seite oder ist sie nicht lesbar, gehören Suche und Verzeichnis
  // noch zur vorigen Seite (lva#1250): ausblenden.
  const tocElement =
    viewMode === "read" && !seiteGesperrt ? (
      <>
      {spokenText.trim() && (
        <ReaderSearch
          blocks={readerBlocks}
          contents={contents}
          active={sectionActive && viewMode === "read"}
          onGo={goToSearchHit}
        />
      )}
      <ReaderContents
        entries={contents}
        current={chapterIndex}
        onGo={goToChapter}
        pages={contentsPages}
        book={book}
        {...startProps}
        onIsbn={
          tab === "original" && activePage
            ? () => setIsbnOpen(true)
            : undefined
        }
      />
      </>
    ) : null;
  const tocRightVisible = !talkShown && filesCollapsed !== "1";
  // lva#1011: aus der Bibliothek geöffnet und noch im selben Buch → Teil der
  // Bibliothek (keine Seitenliste, zurück zum Buch).
  const inLibrary = originCovers(readerOrigin, activePage);
  const backToLibrary = () => {
    requestLibraryBook(readerOrigin?.bookId ?? null);
    window.dispatchEvent(
      new CustomEvent("lv-navigate", { detail: { section: "library" } }),
    );
  };

  return (
    <PageShell
      title={inLibrary ? t("library.title") : t("tts.title")}
      /* Ohne Untertitel (Patrick 01.11.): der Weg steht in der Hilfe. */
      fill
      // Welches Buch ist offen? Mitte der Titelleiste (Patrick 03.11.).
      context={
        activePageTitle
          ? {
              label: t("tts.currentBook", { title: activePageTitle }),
              text: activePageTitle,
              detail:
                tab === "summary"
                  ? openDoc?.title
                  : tab === "translation"
                    ? t("tts.tabTranslation")
                    : undefined,
            }
          : undefined
      }
      actions={
        // Rueckgaengig / Wiederherstellen nur im Modus „Bearbeiten“, wo es
        // etwas rueckgaengig zu machen gibt (ADR-0027 E6). Die Hilfe kommt
        // ueber Profilmenue ▸ Hilfe oder F1 (E4), kein eigener Knopf.
        // Lädt die Seite, ist auch die Historie gesperrt (lva#1250).
        viewMode === "edit" && !seiteGesperrt ? (
          <HistoryButtons
            past={history.past}
            future={history.future}
            present={history.present}
            onUndo={history.undo}
            onRedo={history.redo}
            onJump={history.jump}
          />
        ) : undefined
      }
    >
      {/* Volle Hoehe: Seiten links, Text in der Mitte, Bedienung rechts vom
        Text, Dateien/Hilfe ganz rechts. Nur die Spalten scrollen, der Kopf
        und der Rahmen stehen (Entscheidung Patrick 14.09. abends). */}
      <ReaderDrop onDocument={loadDocument} />
      {inLibrary && (
        <div className="reader-library-bar" data-testid="reader-library-bar">
          <Button
            variant="ghost"
            icon={<ArrowLeft size={16} aria-hidden="true" />}
            onClick={backToLibrary}
            data-testid="reader-library-back"
          >
            {t("library.back")}
          </Button>
        </div>
      )}
      <div
        ref={ws.ref}
        className={`tts-workspace tts-workspace--fill w-full flex gap-4 items-stretch${
          inLibrary ? " tts-workspace--in-library" : ""
        }`}
      >
        {!inLibrary && (
          <PagesSidebar
            pages={pages}
            activeId={activePage}
            collapsed={pagesCollapsed === "1" && !narrow}
            onToggle={() => setPagesCollapsed(pagesCollapsed === "1" ? "0" : "1")}
            onSelect={setActivePage}
            onChanged={() => void reloadPages()}
            onReplaceSpeaker={() => setReplaceSpeaker({})}
            onOpened={() => setMobileLevel("reader")}
            mobileLevel={mobileLevel}
            onBack={() => setMobileLevel("folders")}
            editionNote={
              readerFolders.book
                ? editionNotes(
                    readerFolders.book,
                    t("tts.folders.mainEdition"),
                    t("tts.folders.unknownLang"),
                  )
                : undefined
            }
            emptyLabel={
              readerFolders.visibleIds.length === 0
                ? readerFolders.selection === FOLDER_ALL
                  ? t("tts.folders.noLoose")
                  : undefined
                : undefined
            }
            bookFolder={
              readerFolders.book && folderEntry
                ? {
                    head: (
                      <BookFolderHead
                        book={readerFolders.book}
                        onContinue={continueBook}
                      />
                    ),
                    missing: editionsOf(readerFolders.book)
                      .filter(
                        (e) => e.text?.page_id && !pageIdSet.has(e.text.page_id),
                      )
                      .map((e) => <MissingEdition key={e.id} edition={e} />),
                    after: (
                      <BookFolderGroups
                        book={readerFolders.book}
                        pageIds={pageIdSet}
                        kiDocs={bookKiDocs}
                        activeDoc={
                          tab === "summary" && openDocId && activePage
                            ? { page: activePage, id: openDocId }
                            : null
                        }
                        onOpenPage={openFolderPage}
                        onOpenDoc={openBookKiDoc}
                      />
                    ),
                  }
                : undefined
            }
            width={ws.pages.width}
            contents={tocRightVisible ? null : tocElement}
            visibleIds={readerFolders.visibleIds}
            langOf={readerFolders.langOf}
            folders={(list) => (
              <ReaderFolders
                folders={readerFolders.folders}
                books={readerFolders.books}
                selection={readerFolders.selection}
                onSelect={(key) => {
                  readerFolders.select(key, setActivePage, true);
                  setMobileLevel("list");
                }}
                projekte={readerFolders.projekte}
                countOf={readerFolders.countOf}
                query={readerFolders.query}
                onQuery={readerFolders.setQuery}
                list={list}
                listOpen={readerFolders.listOpen}
                pages={pages}
                recentIds={readerFolders.recentIds}
                activeId={activePage}
                onOpenPage={(id) => {
                  setActivePage(id);
                  setMobileLevel("reader");
                }}
              />
            )}
            pageMenuExtra={pageProjectMenu}
          />
        )}
        {pagesCollapsed !== "1" && !inLibrary && (
          <ResizeHandle
            testId="resize-pages"
            label={t("tts.layout.resizePages")}
            direction={1}
            value={ws.pages.width}
            min={ws.pages.min}
            max={ws.pages.max}
            defaultValue={ws.pages.def}
            onChange={ws.pages.set}
          />
        )}
        <div className="flex-1 min-w-0 min-h-0 flex gap-4">
          <button
            type="button"
            className="tts-mback tts-mback--reader"
            onClick={() => setMobileLevel("list")}
            title={t("tts.folders.backToList")}
            data-testid="mback-reader"
          >
            <ArrowLeft width={18} height={18} aria-hidden="true" />
            {/* Name = „Zurück“ + sichtbarer Titel (WCAG 2.5.3). */}
            <span className="sr-only">{t("tts.folders.back")} </span>
            <span className="min-w-0 truncate">
              {pages.find((p) => p.id === activePage)?.title ?? ""}
            </span>
          </button>
          <div className="tts-editor flex-1 min-w-0 min-h-0 flex flex-col rounded-lg border border-mid-gray/20 bg-background overflow-hidden">
            {truncated && (
              <p className="px-4 pb-2 text-sm text-orange-400">
                {t("tts.truncatedWarning", {
                  limit: truncated.limit,
                  total: truncated.total,
                })}
              </p>
            )}
            {showVramHint && (
              <p className="px-4 pb-2 text-sm text-text/70">
                {t("tts.vramHint")}
              </p>
            )}
            {lastError && (
              <p className="px-4 pb-2 text-sm text-red-500 break-words">
                {lastError}
              </p>
            )}
            {/* overflow-y-auto: reicht der Platz selbst dann nicht (kleines
              Fenster, Korrekturpanel offen), scrollt die Spalte, statt dass
              der Editor unter seine Mindesthoehe gedrueckt wird. */}
            <div
              ref={readerFrameRef}
              className="reader-frame px-4 pb-3 flex-1 min-h-0 flex flex-col gap-2 overflow-y-auto"
              data-reader-theme={viewMode === "read" ? readerTheme : undefined}
              data-fullscreen={fullscreen ? "1" : undefined}
              style={
                awakeShift
                  ? readerFill
                    ? { left: awakeShift, top: awakeShift }
                    : { position: "relative", left: awakeShift, top: awakeShift }
                  : undefined
              }
            >
              {/* Zwei Reiter, ein Feld. Das Original wird nie ueberschrieben —
              die Uebersetzung liegt daneben, nicht darin. Wer zurueckschaltet,
              findet seinen Text unveraendert vor. */}
              <div className="flex flex-wrap items-end gap-x-3 gap-y-1 border-b border-mid-gray/20">
                {/* lva#437: Die Ansichten der Seite stehen immer hier oben im
                    Kopf des Readers, nie in der Seitenliste. */}
                <TabList
                  tabs={readerTabs}
                  value={tab}
                  onChange={setTab}
                  ariaLabel={t("tts.tabsLabel")}
                  className="min-w-0 flex-auto"
                />
                {/* Eigene Breite (flex-auto statt flex-1): reicht der Platz
                    nicht, bricht die Leiste um, statt über den Reitern zu liegen. */}
                <div className="ml-auto max-w-full pb-1">
                  <ReaderToolbar
                    mode={viewMode}
                    canRead={spokenText.trim().length > 0}
                    onMode={chooseViewMode}
                    twoPages={twoPagesStored === "1"}
                    twoPagesTooNarrow={
                      twoPagesStored === "1" &&
                      viewMode === "read" &&
                      pageInfo !== null &&
                      pageInfo.perView === 1
                    }
                    onTwoPages={(two) => setTwoPages(two ? "1" : "0")}
                    fontSize={fontStored}
                    onFontSize={setFontSize}
                    showSpeakers={speakersShown === "1"}
                    onShowSpeakers={(show) => setSpeakersShown(show ? "1" : "0")}
                    follow={follow}
                    onFollow={setFollow}
                    fontFamily={fontFamily}
                    onFontFamily={setFontFamily}
                    theme={readerTheme}
                    onTheme={setReaderTheme}
                    keepAwake={keepAwake}
                    onKeepAwake={toggleKeepAwake}
                    fullscreen={fullscreen}
                    onFullscreen={toggleFullscreen}
                    info={
                      <InfoPopover
                        label={t("tts.writingRules.title")}
                        testId="reader-info"
                      >
                        <p className="mb-1 font-semibold">
                          {t("tts.writingRules.title")}
                        </p>
                <div className="space-y-1.5 text-sm text-text/80">
                  <p>{t("tts.dialogHint")}</p>
                  {pausesOnly ? (
                    <p>
                      {t(
                        engineCaps.paceTags
                          ? "tts.writingRules.pausesAndPace"
                          : "tts.writingRules.pausesOnly",
                        { engine: engineCaps.providerLabel ?? "" },
                      )}
                    </p>
                  ) : (
                    <p>{t("tts.writingRules.tagsIntro")}</p>
                  )}
                  <ul className="list-disc space-y-0.5 ps-4">
                    {!pausesOnly && (
                      <li>
                        <code className="rounded bg-logo-primary/15 px-1 text-text/70">
                          {t("tts.writingRules.example1")}
                        </code>
                      </li>
                    )}
                    <li>
                      <code className="rounded bg-logo-primary/15 px-1 text-text/70">
                        {t("tts.writingRules.example2")}
                      </code>
                    </li>
                    {pausesOnly && engineCaps.paceTags && (
                      <li>
                        <code className="rounded bg-logo-primary/15 px-1 text-text/70">
                          {t("tts.writingRules.examplePace")}
                        </code>
                      </li>
                    )}
                    {!pausesOnly && (
                      <li>
                        <code className="rounded bg-logo-primary/15 px-1 text-text/70">
                          {t("tts.writingRules.example3")}
                        </code>
                      </li>
                    )}
                  </ul>
                </div>
                      </InfoPopover>
                    }
                    terms={
                      tab === "original" ? (
                        <TermsMenu
                          highlight={termsShown === "1"}
                          onHighlight={(on) => setTermsShown(on ? "1" : "0")}
                          count={bookTerms.terms.filter((x) => !x.hidden).length}
                          run={bookTerms.run}
                          busy={kiDocs.run !== null}
                          onExtract={() => void extractTerms()}
                          onCancel={bookTerms.cancel}
                        />
                      ) : undefined
                    }
                    language={
                      tab === "original" && activePage ? (
                        <ReaderLanguage
                          page={activePage}
                          text={spokenText}
                          getOffset={() =>
                            readRangeRef.current?.start ??
                            loadResumePoint(`${activePage}:original`, spokenText) ??
                            0
                          }
                          onOpen={setActivePage}
                        />
                      ) : undefined
                    }
                    bookmarks={
                      <ReaderBookmarks
                        bookmarks={bookmarks}
                        onAdd={addBookmarkHere}
                        onGo={goToBookmark}
                        onRemove={dropBookmark}
                        pageOf={(o) => readerApiRef.current?.pageOfOffset(o) ?? null}
                      />
                    }
                  />
                </div>
              </div>

              {tab === "translation" && translatedLangs.length > 0 && (
                <div
                  role="tablist"
                  aria-label={t("tts.langTabs")}
                  className="flex flex-wrap gap-1"
                  data-testid="translation-lang-tabs"
                >
                  {translatedLangs.map((lang) => {
                    const label =
                      TTS_TARGET_LANGS.find((l) => l.value === lang)?.label ??
                      lang;
                    const active = lang === targetLang;
                    return (
                      <button
                        key={lang}
                        type="button"
                        role="tab"
                        aria-selected={active}
                        onClick={() =>
                          void updateSetting("tts_translate_lang", lang)
                        }
                        data-testid={`lang-tab-${lang}`}
                        className={`cursor-pointer rounded-full border px-3 py-0.5 text-xs transition-colors ${
                          active
                            ? "border-logo-primary bg-logo-primary/15 text-text"
                            : "border-mid-gray/30 text-text/70 hover:text-text"
                        }`}
                      >
                        {label}
                      </button>
                    );
                  })}
                </div>
              )}

              {/* Der Chip-Editor ist Drop-in für die frühere Textarea: die
                native textarea darin bleibt die einzige Wahrheit, Tags
                (`[…]`) erscheinen als Chips im Mirror-Overlay. */}
              {/* Skript-Pruefung: das Korrekturpanel nur nach Klick auf
                "Skript pruefen" -- die Unterstreichung im Text ist davon
                unabhaengig und laeuft (bei Automatik) immer mit. */}
              {panelOpen && scriptCheckOn && spokenText.trim().length > 0 && (
                <div className="pb-2">
                  <ScriptCheckPanel
                    findings={scriptFindings}
                    speakers={speakers}
                    engine={scriptEngine}
                    paceTags={engineCaps.paceTags}
                    uiLang={uiLang}
                    actions={scriptActions}
                    onClose={() => setPanelOpen(false)}
                  />
                </div>
              )}
              <BookSheets
                open={sheet}
                onOpenChange={setSheet}
                renderChat={
                  bookTalkAvailable && sheetsMode
                    ? (close) => renderTalk(close)
                    : undefined
                }
                renderContents={(close) =>
                  viewMode === "read" && !seiteGesperrt && contents.length > 0 ? (
                    <ReaderContents
                      entries={contents}
                      current={chapterIndex}
                      onGo={(entry) => {
                        close();
                        goToChapter(entry);
                      }}
                      pages={contentsPages}
                      book={book}
                      {...startProps}
                    />
                  ) : null
                }
              />
              {/* Seite lädt noch oder ist nicht lesbar (lva#1250): Editor und
                  Leseansicht sind verborgen und gesperrt, damit kein Text einer
                  anderen Seite unter diesem Titel steht. Sie bleiben aber
                  eingehängt: laufende Aufträge (Grammatik, Aufbereiten) sehen
                  den Wechsel und verwerfen ihr Ergebnis. */}
              {seiteGesperrt &&
                (ladeFehler === activePage ? (
                  <div
                    role="alert"
                    className="flex flex-wrap items-center gap-2 rounded-md border border-orange-500/40 bg-orange-500/5 px-3 py-2 text-sm"
                    data-testid="page-load-error"
                  >
                    <TriangleAlert
                      width={16}
                      height={16}
                      className="shrink-0 text-orange-500"
                      aria-hidden="true"
                    />
                    <span className="min-w-0 flex-1">
                      {t("tts.pageLoadError")}
                    </span>
                    <Button
                      size="sm"
                      variant="secondary"
                      data-testid="page-load-retry"
                      onClick={() => setLadeVersuch((n) => n + 1)}
                    >
                      {t("tts.pageLoadRetry")}
                    </Button>
                  </div>
                ) : (
                  <p
                    role="status"
                    className="px-3 py-2 text-sm text-text/70"
                    data-testid="page-loading"
                  >
                    {ladeHinweis ? t("tts.pageLoading") : null}
                  </p>
                ))}
              {/* Übersetzung nicht lesbar (lva#1249): Feld bleibt gesperrt. */}
              {!seiteGesperrt && tab === "translation" && lesefehlerAktiv && (
                <div
                  role="alert"
                  className="flex flex-wrap items-center gap-2 rounded-md border border-orange-500/40 bg-orange-500/5 px-3 py-2 text-sm"
                  data-testid="translation-load-error"
                >
                  <TriangleAlert
                    width={16}
                    height={16}
                    className="shrink-0 text-orange-500"
                    aria-hidden="true"
                  />
                  <span className="min-w-0 flex-1">
                    {t("tts.translationLookupFailed", {
                      error: feldFehler ?? "",
                    })}
                  </span>
                  <Button
                    size="sm"
                    variant="secondary"
                    data-testid="translation-load-retry"
                    onClick={() => setLeseVersuch((n) => n + 1)}
                  >
                    {t("tts.pageLoadRetry")}
                  </Button>
                </div>
              )}
              {!seiteGesperrt && tab === "translation" && standOffen && (
                <div
                  role="alert"
                  className="flex flex-wrap items-center gap-2 rounded-md border border-orange-500/40 bg-orange-500/5 px-3 py-2 text-sm"
                  data-testid="translation-status-unknown"
                >
                  <TriangleAlert
                    width={16}
                    height={16}
                    className="shrink-0 text-orange-500"
                    aria-hidden="true"
                  />
                  <span className="min-w-0 flex-1">
                    {t("tts.translationStatus.unknown")}
                    {fremderAuftrag && (
                      <> {t("tts.translationStatus.otherSelection")}</>
                    )}
                    {!fremderAuftrag && abbruchAngefordert && (
                      <>
                        {" "}
                        {t("tts.translationStatus.cancelRequested")}{" "}
                        {t("tts.translationStatus.unlockWarning")}
                      </>
                    )}
                  </span>
                  {hinweisKennung && !abbruchAngefordert && (
                    <Button
                      size="sm"
                      variant="secondary"
                      data-testid="translation-status-cancel"
                      disabled={abbrechend}
                      onClick={() => void brichAuftragAb()}
                    >
                      {t("tts.translationStatus.cancel")}
                    </Button>
                  )}
                  {!fremderAuftrag && abbruchAngefordert && (
                    <Button
                      size="sm"
                      variant="secondary"
                      data-testid="translation-status-unlock"
                      disabled={abbrechend}
                      onClick={gibUnbestaetigtFrei}
                    >
                      {t("tts.translationStatus.unlockAnyway")}
                    </Button>
                  )}
                </div>
              )}
              {!seiteGesperrt &&
                tab === "translation" &&
                markiertHier && (
                  <div
                    role="alert"
                    className="flex flex-wrap items-center gap-2 rounded-md border border-orange-500/40 bg-orange-500/5 px-3 py-2 text-sm"
                    data-testid="translation-status-unconfirmed"
                  >
                    <TriangleAlert
                      width={16}
                      height={16}
                      className="shrink-0 text-orange-500"
                      aria-hidden="true"
                    />
                    <span className="min-w-0 flex-1">
                      {t("tts.translationStatus.unconfirmed")}
                    </span>
                  </div>
                )}
              <div
                ref={seitenInhaltRef}
                className={seiteGesperrt ? "hidden" : "contents"}
                aria-hidden={seiteGesperrt || undefined}
                data-testid="page-content"
              >
              {tab === "summary" && activePage && openDoc && (
                <KiDocumentHeader
                  pageId={activePage}
                  doc={openDoc}
                  playing={playingDocId === openDoc.id}
                  run={kiDocs.run}
                  onBack={() => openKiDocument(null)}
                  onBeforeExport={flushDocSave}
                />
              )}
              {tab === "summary" && activePage && !openDocId ? (
                <KiDocumentsPanel
                  pageId={activePage}
                  state={kiDocs}
                  filter={kiFilter}
                  onFilter={setKiFilter}
                  playingDocId={playingDocId}
                  onOpen={(doc) => openKiDocument(doc.id)}
                  onPlay={(doc) => {
                    docAutoplay.current = doc.id;
                    openKiDocument(doc.id);
                  }}
                  onNew={summarize}
                  onDeleted={(id) => {
                    if (sessionDocId.current === id) stopSpeaking();
                  }}
                />
              ) : viewMode === "read" ? (
                // Kurzbuch (lva#205): Überblick neben dem Lesetext. Ohne
                // Kurzbuch sind alle Hüllen `contents` und ändern nichts.
                <div className={kurzbuch ? "kurzbuch-host" : "contents"}>
                <div className={kurzbuch ? "kurzbuch" : "contents"}>
                {kurzbuch && activePage && openDoc && (
                  <KurzbuchPanel
                    kb={kurzbuch}
                    pageId={activePage}
                    docId={openDoc.id}
                    language={openDoc.language ?? null}
                    title={pages.find((p) => p.id === activePage)?.title ?? openDoc.title}
                    current={playingDocId === openDoc.id ? readRange : null}
                    playing={playingDocId === openDoc.id}
                    canResume={resumeAt !== null}
                    onPlayFrom={(offset) => {
                      setFollow(true);
                      void speakFrom(offset, false);
                    }}
                    onResume={() => void speakNow()}
                    onStop={stopSpeaking}
                  />
                )}
                <div className={kurzbuch ? "kurzbuch__reader" : "contents"}>
                <ReaderView
                  text={spokenText}
                  speakers={speakers}
                  lang={tab === "translation" ? targetLangCode(targetLang) : uiLang}
                  current={flash ?? (sessionHere() ? readRange : null)}
                  clock={flash === null && sessionHere() ? sentenceClock : null}
                  marks={readerMarks}
                  terms={tab === "original" ? bookTerms.marks : undefined}
                  onTerm={(mark) => void openTerm(mark)}
                  twoPages={twoPagesStored === "1"}
                  fontSize={Number(fontStored)}
                  fontFamily={fontFamily}
                  showSpeakers={speakersShown === "1"}
                  follow={follow}
                  onFollowChange={setFollow}
                  onActivate={(offset) => {
                    setFollow(true);
                    void speakFrom(offset, false);
                  }}
                  onSpeakerMenu={(name) => setReplaceSpeaker({ from: name })}
                  onPronunciation={(word) => {
                    setLexikonStartWort(word);
                    setLexikonOffen(true);
                  }}
                  onPageInfo={setPageInfo}
                  apiRef={readerApiRef}
                  title={pages.find((p) => p.id === activePage)?.title}
                />
                </div>
                </div>
                </div>
              ) : (
              <>
              {tab === "translation" &&
                fruehere !== null &&
                fruehere.lang === targetLang &&
                fruehere.text === text && (
                  <div
                    role="status"
                    className="flex flex-wrap items-center gap-2 rounded-md border border-mid-gray/30 bg-mid-gray/5 px-3 py-2 text-sm"
                    data-testid="earlier-translation"
                  >
                    <span className="min-w-0 flex-1">
                      {t("tts.earlierTranslation")}
                    </span>
                    <Button
                      size="sm"
                      variant="primary"
                      data-testid="earlier-translation-take"
                      onClick={fruehereUebernehmen}
                    >
                      {t("tts.earlierTranslationTake")}
                    </Button>
                    <Button
                      size="sm"
                      variant="secondary"
                      data-testid="earlier-translation-dismiss"
                      onClick={() => setFruehere(null)}
                    >
                      {t("tts.earlierTranslationDismiss")}
                    </Button>
                  </div>
                )}
              {/* Editor-Menü (Suchen/Ersetzen, Rechtschreibung, Format,
                  Bereinigen, KI) über dem Textfeld. */}
              <EditorMenu
                value={
                  tab === "original"
                    ? text
                    : tab === "translation"
                      ? spokenText
                      : summary
                }
                onChange={(v) => {
                  if (tab === "original") setText(v);
                  else if (tab === "translation") korrigiere(v);
                  else setSummary(v);
                }}
                readOnly={
                  (tab === "translation" && (streaming || !feldBereit)) ||
                  seiteGesperrt
                }
                apiRef={editorApiRef}
                auftrag={editorAuftrag}
                inhalt={`${activePage ?? ""}|${textSeite.current ?? ""}#${ladeNr.current}|${tab}`}
                dokument={
                  activePage && tab === "original"
                    ? lexikonBuch
                      ? // Buch der Bibliothek: Buchregeln und KI-Korrektur kapitelweise (lva#976).
                        { art: "buch", id: lexikonBuch, fassung_id: null }
                      : { art: "seite", id: activePage, fassung_id: null }
                    : undefined
                }
                spellCheck={spellStored === "1"}
                onSpellCheck={(on) => setSpellStored(on ? "1" : "0")}
                pasteCleanup={pasteStored === "1"}
                pasteLog={pasteLog}
                pasteChecking={pasteChecking}
                pasteLogRequest={pasteLogRequest}
                aufbereitenAnfrage={aufbereitenAnfrage}
                onAufbereitenAnfrage={aufbereitenErledigt}
                onPasteLogChange={(change) =>
                  activePage
                    ? writePasteLog(activePage, change)
                    : Promise.resolve(false)
                }
                onPasteCleanup={
                  tab === "original"
                    ? (on) => setPasteStored(on ? "1" : "0")
                    : undefined
                }
                onTidy={tab === "original" ? () => setPrepOpen(true) : undefined}
                tidying={tidying}
              />
              <div className="tts-editor__fill flex-1 min-h-[160px]">
                {tab === "original" ? (
                  <TtsChipEditor
                    value={text}
                    onChange={setText}
                    providers={chipProviders}
                    insertApiRef={editorApiRef}
                    pausesOnly={pausesOnly}
                    engineLabel={engineCaps.providerLabel ?? undefined}
                    spellCheck={spellStored === "1"}
                    cleanPaste={pasteStored === "1"}
                    onPasteRecord={recordPaste}
                    onOpenPasteLog={() => setPasteLogRequest((n) => n + 1)}
                    docKey={activePage}
                    placeholder={t("tts.inputPlaceholder")}
                    readOnly={seiteGesperrt}
                    className="w-full"
                    suggestions={tagSuggestions}
                    onResolveSuggestion={resolveTagSuggestion}
                    findings={editorFindings}
                    onUndo={history.undo}
                    onRedo={history.redo}
                    onSpeakFrom={(offset, onlyOne) =>
                      void speakFrom(offset, onlyOne)
                    }
                    onReplaceSpeakerEverywhere={(name) =>
                      setReplaceSpeaker({ from: name })
                    }
                  />
                ) : tab === "translation" ? (
                  <TtsChipEditor
                    value={spokenText}
                    onChange={(v) => {
                      korrigiere(v);
                    }}
                    providers={chipProviders}
                    insertApiRef={editorApiRef}
                    pausesOnly={pausesOnly}
                    engineLabel={engineCaps.providerLabel ?? undefined}
                    spellCheck={spellStored === "1"}
                    placeholder={t("tts.translationPlaceholder")}
                    // Seite, Sprache und Freigabe: ein spätes Einfügen oder
                    // Ersetzen gilt nur, solange genau sie offen sind.
                    docKey={`${activePage ?? ""}|${targetLang}|${automat.feld.art === "bereit" && !automat.start ? automat.gen : "-"}`}
                    readOnly={seiteGesperrt || !feldBereit}
                    className="w-full"
                    lang={targetLangCode(targetLang)}
                    findings={editorFindings}
                    onUndo={history.undo}
                    onRedo={history.redo}
                    onSpeakFrom={(offset, onlyOne) =>
                      void speakFrom(offset, onlyOne)
                    }
                    onReplaceSpeakerEverywhere={(name) =>
                      setReplaceSpeaker({ from: name })
                    }
                  />
                ) : (
                  <TtsChipEditor
                    value={summary}
                    onChange={setSummary}
                    providers={chipProviders}
                    insertApiRef={editorApiRef}
                    pausesOnly={pausesOnly}
                    engineLabel={engineCaps.providerLabel ?? undefined}
                    spellCheck={spellStored === "1"}
                    placeholder={t("tts.summaryPlaceholder")}
                        readOnly={seiteGesperrt}
                    className="w-full"
                    findings={editorFindings}
                    onUndo={history.undo}
                    onRedo={history.redo}
                    onSpeakFrom={(offset, onlyOne) =>
                      void speakFrom(offset, onlyOne)
                    }
                    onReplaceSpeakerEverywhere={(name) =>
                      setReplaceSpeaker({ from: name })
                    }
                  />
                )}
              </div>
              </>
              )}
              </div>
              {liveOn && liveLang && !seiteGesperrt && (
                <ReaderLiveCaption
                  target={liveLang}
                  state={live.state}
                  units={live.units}
                  text={spokenText}
                  offset={liveOffset}
                  endOffset={readRange?.end}
                  onOpenExisting={() => {
                    const value = TTS_TARGET_LANGS.find(
                      (l) => l.code === liveLang,
                    )?.value;
                    if (value) void updateSetting("tts_translate_lang", value);
                    setLiveLang(null);
                    setTab("translation");
                  }}
                  onClose={() => setLiveLang(null)}
                />
              )}
              <ReaderPlayerBar
                speaking={speaking}
                canPlay={sprechbar && spokenText.trim().length > 0}
                canSeek={canResume || speaking}
                onPlayPause={speaking ? pauseSpeaking : () => void speak()}
                onSeek={(delta) => {
                  setFollow(true);
                  seekSentence(delta);
                }}
                onParagraph={(delta) => {
                  // Absatzsprung (lva#781): ab dem Absatzanfang vorlesen.
                  // Schnelle Folgeklicks zählen vom zuletzt angesteuerten
                  // Absatz weiter, nicht von der noch alten Lesestelle.
                  const pending = paragraphPendingRef.current;
                  const at =
                    pending && Date.now() - pending.t < 1500
                      ? pending.at
                      : (readRangeRef.current?.start ??
                        resumeAt ??
                        textStartRef.current);
                  const target = paragraphTarget(spokenText, at, delta);
                  if (target === null) return;
                  setFollow(true);
                  void speakFrom(target, false);
                  paragraphPendingRef.current = { at: target, t: Date.now() };
                }}
                onStop={stopSpeaking}
                voiceName={voiceLabel}
                voice={(close) => (
                  <div className="grid gap-2" data-testid="reader-voice-picker">
                    {voicePickerOf(false, { onPicked: close })}
                    {selectedVoiceNotSetUp && (
                      <button
                        type="button"
                        className="reader-popover__item text-amber-700 dark:text-amber-400"
                        onClick={() => openModelsArea("voices")}
                        data-testid="reader-voice-setup"
                      >
                        <TriangleAlert width={14} height={14} aria-hidden="true" />
                        {noVoiceSetUp
                          ? t("tts.voices.noEngineHint")
                          : t("tts.voices.notSetUpHint")}
                      </button>
                    )}
                  </div>
                )}
                language={languageMenu}
                speed={getSetting("tts_speed") ?? 1.0}
                speeds={SPEEDS}
                speedLabel={speedLabel}
                onSpeed={(value) => void updateSetting("tts_speed", value)}
                flow={getSetting("tts_flow") ?? 0.5}
                onFlow={(value) => void updateSetting("tts_flow", value)}
                progress={
                  speakProgress && sessionHere()
                    ? {
                        position: currentIndex ?? speakProgress.position,
                        total: speakProgress.total,
                      }
                    : null
                }
                estimateSeconds={readEstimate}
                clock={sessionHere() ? sentenceClock : null}
                page={viewMode === "read" ? pageInfo : null}
                onJumpToPage={(n) => {
                  setFollow(false);
                  readerApiRef.current?.goToPage(n);
                }}
                onSeekFraction={(fraction) => {
                  // Sprung an die Stelle im Text: ab dem Satz dort vorlesen.
                  const offset = Math.round(fraction * spokenText.length);
                  setFollow(true);
                  void speakFrom(offset, false);
                }}
                onSleep={pauseSpeaking}
                resumable={resumeAt !== null && !canResume && !speaking}
                resumePage={resumePage}
                // Lädt die Seite, gehören die Kapitel noch der vorigen (lva#1250).
                chapter={
                  seiteGesperrt ? null : (contents[chapterIndex]?.title ?? null)
                }
                chapters={seiteGesperrt ? [] : playerChapters}
                chapterIndex={chapterIndex}
                onChapter={(i) => {
                  if (seiteGesperrt) return;
                  const entry = contents[i];
                  if (entry) goToChapter(entry);
                }}
                dock={
                  rightHidden
                    ? (inPopover) => (
                        <>
                          {/* In der Zeile sind die Hinweise unter der Stimme
                            verborgen: fehlt eine eingerichtete Stimme, steht
                            der Weg dorthin als Warnknopf daneben. */}
                          {selectedVoiceNotSetUp && (
                            <button
                              type="button"
                              className="flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-md text-amber-700 hover:bg-mid-gray/15 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary dark:text-amber-400"
                              aria-label={t("tts.voices.setUp")}
                              title={
                                noVoiceSetUp
                                  ? t("tts.voices.noEngineHint")
                                  : t("tts.voices.notSetUpHint")
                              }
                              onClick={() => openModelsArea("voices")}
                              data-testid="reader-dock-voice-setup"
                            >
                              <TriangleAlert
                                width={16}
                                height={16}
                                aria-hidden="true"
                              />
                            </button>
                          )}
                          {readAloudActions(!inPopover)}
                        </>
                      )
                    : undefined
                }
                onRestart={() => {
                  forgetResumePoint(resumeKeyRef.current);
                  // „Von vorn“ heißt: am Anfang des Inhalts (wie Play danach).
                  const at = textStartRef.current;
                  if (at > 0) readerApiRef.current?.revealOffset(skipHeadingMark(spokenText, at));
                  else readerApiRef.current?.goToPage(0);
                }}
              />
            </div>
          </div>
          {/* Bedienung rechts vom Text: Transport, Tempo, Stimme, Speichern,
            aktueller Satz, Ausdruck & Sprechstil, Schreibregeln. Scrollt fuer
            sich, wenn die Klappen offen sind. */}
          {/* Rechte Spalte: gestapelt sind Bedienung und Dateien EINE Spalte
            (Griff davor, Breite ws.right); nebeneinander loest sich der
            Rahmen auf (display: contents) und die beiden stehen wie frueher
            als Geschwister neben dem Editor, der Griff sitzt vor den Dateien. */}
          {!rightHidden && (
            <>
          {ws.stacked && (
            <ResizeHandle
              testId="resize-right"
              label={t("tts.layout.resizeRight")}
              direction={-1}
              value={ws.right.width}
              min={ws.right.min}
              max={ws.right.max}
              defaultValue={ws.right.def}
              onChange={ws.right.set}
            />
          )}
          <div
            data-testid="tts-right-column"
            className={ws.stacked ? "tts-right-column--stacked" : "contents"}
            style={
              ws.stacked
                ? ({ "--tts-w": `${ws.right.width}px` } as React.CSSProperties)
                : undefined
            }
          >
            {talkShown && (
              <section
                data-testid="tts-talk-column"
                className={`flex min-h-0 flex-col overflow-hidden rounded-lg border border-mid-gray/20 ${
                  ws.stacked ? "flex-1" : "shrink-0"
                }`}
                style={ws.stacked ? undefined : { width: ws.right.width }}
                aria-label={t("tts.bookTalk.tab")}
              >
                <div
                  role="tablist"
                  aria-label={t("tts.bookTalk.region")}
                  className="flex shrink-0 gap-1 border-b border-mid-gray/20 px-2 pt-1"
                  onKeyDown={(e) => {
                    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
                    e.preventDefault();
                    switchTalk(e.key === "ArrowLeft" ? "0" : "1");
                  }}
                >
                  <button
                    type="button"
                    role="tab"
                    id="tts-tab-controls-id"
                    aria-selected={false}
                    tabIndex={-1}
                    className="cursor-pointer rounded-t px-3 py-1.5 text-sm text-text/70 hover:text-text"
                    onClick={() => switchTalk("0")}
                    data-testid="tts-tab-controls"
                  >
                    {t("tts.controls")}
                  </button>
                  <button
                    type="button"
                    role="tab"
                    id="tts-tab-talk-id"
                    aria-selected
                    aria-controls="tts-talk-panel"
                    tabIndex={0}
                    className="cursor-default border-b-2 border-logo-primary px-3 py-1.5 text-sm font-semibold"
                    data-testid="tts-tab-talk"
                  >
                    {t("tts.bookTalk.tab")}
                  </button>
                </div>
                <div
                  role="tabpanel"
                  id="tts-talk-panel"
                  aria-labelledby="tts-tab-talk-id"
                  className="min-h-0 flex-1"
                >
                  {renderTalk()}
                </div>
              </section>
            )}
            {!talkShown && (
            <aside
              data-testid="tts-controls"
              className={`tts-controls shrink-0 min-h-0 overflow-y-auto space-y-3 pe-1 ${
                ws.stacked ? "tts-controls--stacked" : "w-72"
              }`}
              aria-label={t("tts.controls")}
            >
              <div className="flex gap-1 items-start">
                {/* Transport per design system: round glyph buttons, exactly one
                primary. Reading aloud is playback, so it gets the same family
                as every audio player in the app — not text buttons. */}
                {/* Vollstaendige Transportzeile nach Katalog: von der Mitte nach
                aussen — Hauptschalter, daneben die Satzspruenge; hinter dem
                Trenner die Aktionen, die die Wiedergabe nicht fortbewegen.
                Statt ±15 s stehen hier Saetze: vorgelesener Text ist satzweise
                aufgebaut, eine Sekundenmarke gibt es darin nicht. */}
                {/* Transport, Tempo und Fortschritt stehen in der Spielerleiste
                  unter dem Text (lva#148, Codex: Fortschritt und Transport
                  zusammen, getrennt vom Bearbeiten). */}
                {/* Die Stimme dort, wo man sie wechselt: beim Hoeren. Wechsel
                  wirkt sofort — eine laufende Wiedergabe stellt am aktuellen
                  Satz um. Leerer Wert = Standardstimme (Seed). Verwaltung
                  (aufnehmen, importieren, loeschen) unten bei den
                  Einstellungen. */}
                {/* Die Wahl in Worten: mit Sprechern oder alles in einer
                  Stimme. Kein Dauertext mehr in der schmalen Spalte, sondern
                  Tooltip beim Ueberfahren/Fokussieren und Beschreibung fuer
                  Screenreader (aria-describedby) -- sonst wundert man sich,
                  warum die Marker nicht mehr umschalten. */}
                {voiceHints}
                {bookTalkAvailable && !sheetsMode && (
                  <button
                    type="button"
                    className="flex h-9 shrink-0 cursor-pointer items-center gap-1 rounded-md px-2 text-sm text-text/80 hover:bg-mid-gray/15 hover:text-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary"
                    onClick={() => switchTalk("1")}
                    data-testid="tts-tab-talk-open"
                  >
                    <MessageSquare width={16} height={16} aria-hidden="true" />
                    {t("tts.bookTalk.tab")}
                  </button>
                )}
                {/* Ganze Spalte ausblenden (Variante A): Stimme und Werkzeuge
                  ziehen dann in die Spielerleiste unter dem Text. */}
                <button
                  type="button"
                  className="flex h-9 w-8 shrink-0 cursor-pointer items-center justify-center rounded-md text-text/70 hover:bg-mid-gray/15 hover:text-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary"
                  aria-label={t("tts.layout.hideColumn")}
                  title={t("tts.layout.hideColumn")}
                  onClick={() => setRightHidden("1")}
                  data-testid="right-column-hide"
                >
                  <PanelRightClose width={16} height={16} aria-hidden="true" />
                </button>
              </div>
              {readAloudActions(false)}
              {speaking && currentSentence && viewMode === "edit" && (
                <p className="text-sm italic text-text/70 border-s-2 border-logo-primary ps-2">
                  {currentSentence}
                </p>
              )}
            </aside>
            )}
            {!talkShown && !ws.stacked && filesCollapsed !== "1" && (
              <ResizeHandle
                testId="resize-right"
                label={t("tts.layout.resizeFiles")}
                direction={-1}
                value={ws.right.width}
                min={ws.right.min}
                max={ws.right.max}
                defaultValue={ws.right.def}
                onChange={ws.right.set}
              />
            )}
            {helpOpen && !rightHidden && (
              <TtsHelpDock onClose={() => setHelpOpenValue("0")} />
            )}
            {!talkShown && (
            <FilesSidebar
              pageId={activePage}
              collapsed={filesCollapsed === "1"}
              onToggle={() =>
                setFilesCollapsed(filesCollapsed === "1" ? "0" : "1")
              }
              width={ws.right.width}
              stacked={ws.stacked}
              onLayoutToggle={ws.toggleLayout}
              contents={tocElement}
              /* Der Text einer erzeugten Aufnahme zurueck in den Editor: die eine
             falsche Zeile aendern und erneut erzeugen. Die unveraenderten
             Saetze kommen dann aus dem Satz-Cache, nur die geaenderten gehen
             durch die Engine — ein Hoerspiel muss dafuer nicht neu entstehen. */
              onUseText={(value) => {
                // Lädt die Seite noch, gehört das Feld keiner Seite (lva#1250).
                if (seiteGesperrt) return;
                setTab("original");
                setText(value);
              }}
            />
            )}
          </div>
            </>
          )}

          {/* Hilfe bleibt auch bei ausgeblendeter Spalte erreichbar. */}
          {helpOpen && rightHidden && (
            <TtsHelpDock onClose={() => setHelpOpenValue("0")} />
          )}
          {/* Ausgeblendete rechte Spalte: derselbe Streifen wie links. */}
          {rightHidden && (
            <ColumnStrip
              side="right"
              label={t("tts.layout.showColumn")}
              onClick={() => setRightHidden("0")}
              testId="right-column-show"
            />
          )}

          <Dialog
            open={checkDialog !== null}
            onOpenChange={(isOpen) => {
              if (!isOpen) setCheckDialog(null);
            }}
            title={t("tts.scriptCheck.dialogTitle", {
              count: scriptFindings.length,
            })}
            closeLabel={t("tts.scriptCheck.dialogCancel")}
            footer={
              <>
                <Button
                  variant="secondary"
                  onClick={() => setCheckDialog(null)}
                >
                  {t("tts.scriptCheck.dialogCancel")}
                </Button>
                <Button
                  variant="primary"
                  data-testid="script-check-proceed"
                  onClick={() => {
                    const action = checkDialog;
                    setCheckDialog(null);
                    if (action === "speak") void speakNow();
                    if (action === "save") void saveSpokenAudioNow();
                  }}
                >
                  {checkDialog === "save"
                    ? t("tts.scriptCheck.dialogSaveAnyway")
                    : t("tts.scriptCheck.dialogSpeakAnyway")}
                </Button>
              </>
            }
          >
            <p className="text-sm text-text/80">
              {t("tts.scriptCheck.dialogBody", {
                count: scriptFindings.length,
              })}
            </p>
          </Dialog>

          <ReplaceSpeakerDialog
            open={replaceSpeaker !== null}
            onOpenChange={(isOpen) => {
              if (!isOpen) setReplaceSpeaker(null);
            }}
            speakers={speakers}
            providerId={providerEngineId}
            pages={pages}
            activePageId={activePage}
            active={{ text, summary, voices: tabVoices }}
            onApplyActive={(next) => {
              if (seiteGesperrt) return;
              setText(next.text);
              setSummary(next.summary);
              setTabVoices(next.voices);
            }}
            aktivAuftrag={() => {
              const stand = ladestand();
              const dokument = openDocIdRef.current;
              return (ersetze) => {
                if (!giltNoch(stand)) return false;
                // Auf den jetzigen Stand anwenden: inzwischen Getipptes bleibt.
                // Ist inzwischen ein anderes KI-Dokument offen, bleibt es
                // unberührt.
                const gleichesDokument = openDocIdRef.current === dokument;
                const next = ersetze({
                  text: textRef.current,
                  summary: gleichesDokument ? summaryRef.current : "",
                  voices: tabVoicesRef.current,
                });
                if (next) {
                  setText(next.text);
                  if (gleichesDokument) setSummary(next.summary);
                  setTabVoices(next.voices);
                }
                return true;
              };
            }}
            onSaved={() => void reloadPages()}
            initialFrom={replaceSpeaker?.from}
          />
          {voiceMenu.menu}
          <KiDocumentDialog
            pageId={activePage || null}
            open={kiDialogOpen}
            onOpenChange={setKiDialogOpen}
            text={text}
            templates={kiDocs.templates}
            readingAt={
              kiDialogOpen && activePage
                ? loadResumePoint(`${activePage}:original`, text)
                : null
            }
            selection={kiSelection}
            onCreate={createKiDocument}
          />
          <TermDialog
            term={termOpen ? (bookTerms.byId.get(termOpen.mark.termId) ?? null) : null}
            page={termOpen?.mark.page ?? null}
            open={termOpen !== null}
            onOpenChange={(o) => !o && closeTerm()}
            autoRead={termAutoRead === "1"}
            onAutoRead={(on) => setTermAutoRead(on ? "1" : "0")}
            speaking={termSpeaking}
            onSpeak={() => termOpen && void speakExplanation(termOpen.mark)}
            onStopSpeaking={() => void stopExplanation()}
            onContinue={() => void continueAfterTerm()}
            canContinue={termOpen?.resumeAt != null}
            onMore={() => {
              const term = termOpen && bookTerms.byId.get(termOpen.mark.termId);
              if (!term) return;
              openUrl(
                searchUrl(termPreset, termCustomUrl, term.term, uiLang),
              ).catch(() => toast.error(t("tts.terms.openFailed")));
            }}
            preset={termPreset}
            onPreset={setTermPreset}
            customUrl={termCustomUrl}
            onCustomUrl={setTermCustomUrl}
          />
          <IsbnDialog
            open={isbnOpen}
            onOpenChange={setIsbnOpen}
            initialIsbn={isbnGuess}
            onApply={applyIsbnBook}
          />
          <SpeakerSwapDialog
            open={swapOpen}
            onOpenChange={setSwapOpen}
            sources={speakersInText(translation ?? "", langVoices)}
            voices={langVoices}
            targetLang={targetLang}
            targetCode={targetLangCode(targetLang)}
            initial={swapInitial}
            onApply={applySpeakerSwap}
          />
          <ExportDialog
            book={exportBook}
            preselect={
              tab === "translation"
                ? [`translation:${targetLang}`]
                : tab === "summary" && openDocId
                  ? [`doc:${openDocId}`]
                  : ["original"]
            }
            onClose={() => setExportBook(null)}
          />
          <ScriptWorkshopDialog
            open={workshopOpen}
            onOpenChange={setWorkshopOpen}
            pages={pages}
            activePageId={activePage}
            onCreatePage={createPageWithText}
            onPagesChanged={() => void reloadPages()}
          />
          <AusspracheDialog
            open={lexikonOffen}
            onOpenChange={setLexikonOffen}
            buchId={lexikonBuch}
            seiteId={activePage || null}
            dokumentText={text}
            startWort={lexikonStartWort || undefined}
          />
          <TextPrepDialog
            open={prepOpen}
            onOpenChange={setPrepOpen}
            running={prepStep}
            starting={tidying && prepStep === null}
            onRun={(steps, key) => void tidyText(steps, key)}
            onCancel={cancelPrep}
            buch={lexikonBuch !== null}
            onOpenBook={() => {
              // Der Dialog hängt am Editor des Originals, nicht an der Leseansicht.
              setTab("original");
              setModeNow("edit");
              setAufbereitenAnfrage(true);
            }}
          />
          <SpeechConfirmDialog
            open={speechConfirmOpen}
            onOpenChange={setSpeechConfirmOpen}
            onStart={() => void speechText()}
          />
          <Dialog
            open={urlDialogOpen}
            onOpenChange={setUrlDialogOpen}
            title={t("tts.add.urlDialogTitle")}
            closeLabel={t("tts.stopConfirmCancel")}
            footer={
              <>
                <Button
                  variant="secondary"
                  onClick={() => setUrlDialogOpen(false)}
                >
                  {t("tts.stopConfirmCancel")}
                </Button>
                <Button
                  onClick={() => {
                    setUrlDialogOpen(false);
                    void loadUrl();
                  }}
                  disabled={loadingSource || sourceUrl.trim().length === 0}
                >
                  {t("tts.summary.loadUrl")}
                </Button>
              </>
            }
          >
            <Input
              type="text"
              value={sourceUrl}
              onChange={(e) => setSourceUrl(e.target.value)}
              placeholder={t("tts.summary.urlPlaceholder")}
              className="w-full"
              autoFocus
              onKeyDown={(e) => {
                if (e.key === "Enter" && sourceUrl.trim()) {
                  setUrlDialogOpen(false);
                  void loadUrl();
                }
              }}
            />
          </Dialog>
        </div>
      </div>
      {voiceInFooter}
    </PageShell>
  );
};
