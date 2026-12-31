import { create } from "zustand";
import { useProjektRaum } from "@/lib/projektRaum";
import { invoke } from "@tauri-apps/api/core";
import {
  DEFAULT_CALL_CONFIG,
  DEFAULT_SYSTEM_PROMPT,
  START_ABORTED,
  VoiceCallEngine,
  type Aufnahme,
  type CallConfig,
  type CallReady,
  type CallState,
  type AssistentStand,
  type CallUsageEvent,
  type TurnMetrics,
} from "@/components/voice-call/engine";
import { sendFeedback } from "@/components/voice-call/speechLearning";
import { SUBSCRIPTION_PROVIDERS } from "@/components/settings/meetings/DocUsageLine";
import { DEFAULT_TURN_CONFIG } from "@/components/voice-call/turnTaking";
import type { Jump } from "@/components/voice-call/globalContext";
import {
  DEFAULT_ORCHESTRATION,
  SOUVERAENITAET_STUFEN,
  type CallStatus,
} from "@/components/voice-call/orchestration";
import {
  zusammen,
  type ProjektBindung,
  type ProjektHinweis,
} from "@/components/voice-call/projekt";
import { denkOffenSetzen, mitQuellen } from "@/stores/voiceLines";
import {
  aktuelleWirkung,
  useAssistentStore,
  wirkungSignatur,
} from "@/stores/assistentStore";
import {
  LOCAL_USER_ID,
  MAX_ENTRY_CHARS,
  VOICEBOT_ID,
  deriveTitle,
  mergeUsage,
  usageFromExt,
  usageToExt,
  type ConversationDetail,
  type ConversationRecord,
  type ConversationSummary,
  type HistoryAttachment,
  type NewEntry,
  type StoredEntry,
} from "@/stores/voiceHistory";

/** Schlüssel der gespeicherten Gesprächseinstellungen (unverändert seit Stufe 0). */
export const VOICE_CALL_CONFIG_KEY = "voice-call.config";

/** Schlüssel des Hauptgesprächs (Kennung des gespeicherten Gesprächs). */
export const MAIN_CONVERSATION_KEY = "voice-call.main";

/**
 * Kontext des Hauptgesprächs: höchstens so viele Nachrichten (vier Wechsel) gehen an die KI.
 * Der Textverlauf bleibt vollständig; nur der Kontext der KI bleibt klein.
 */
export const MAIN_HISTORY_LIMIT = 8;

/** Nach so langer Pause beginnt das Hauptgespräch ohne alten Kontext (Verlauf bleibt). */
export const MAIN_FRESH_AFTER_MS = 30 * 60 * 1000;

function loadMainConversationId(): string | null {
  try {
    const id = window.localStorage.getItem(MAIN_CONVERSATION_KEY);
    return id && id.trim() ? id : null;
  } catch {
    return null;
  }
}

function saveMainConversationId(id: string | null): void {
  try {
    if (id) window.localStorage.setItem(MAIN_CONVERSATION_KEY, id);
    else window.localStorage.removeItem(MAIN_CONVERSATION_KEY);
  } catch {
    /* ohne Speicher beginnt das nächste Hauptgespräch neu */
  }
}

/**
 * Kontext der KI fürs Hauptgespräch: nur Zeilen der letzten `freshAfterMs`, davon die letzten
 * `limit`. Nach einer langen Pause ist er leer: keine veralteten Informationen, keine Token
 * für Altes. Rein, damit es prüfbar ist.
 */
export function compactMainHistory(
  lines: Pick<VoiceLine, "role" | "text" | "at" | "turnId" | "final">[],
  now: number,
  limit = MAIN_HISTORY_LIMIT,
  freshAfterMs = MAIN_FRESH_AFTER_MS,
): { role: "user" | "assistant"; content: string; turnId?: string }[] {
  const last = lines[lines.length - 1];
  if (!last || now - last.at > freshAfterMs) return [];
  return lines
    .filter(
      (l) => l.final !== false && l.text.trim() && now - l.at <= freshAfterMs,
    )
    .slice(-limit)
    .map((l) => ({ role: l.role, content: l.text, turnId: l.turnId }));
}

export type VoiceSettingsTab =
  "talk" | "voice" | "recognition" | "knowledge" | "models";

/** Ein geprüfter Beleg einer Antwort (Anzeige, nicht gesprochen). */
export interface VoiceSource {
  k: number;
  kind: string;
  title: string;
  page: number | null;
  jump: Jump;
}

/**
 * Woher eine Eingabe stammt (lva#1414): selbst getippt, eingefügt oder diktiert; von der App gestellt
 * (z. B. ein Geschichtenauftrag); oder aus dem Projektraum, dort entscheidet das Projekt.
 */
export type Herkunft = "selbst" | "app" | "projekt";

export interface VoiceLine {
  id: number;
  role: "user" | "assistant";
  text: string;
  final?: boolean;
  interrupted?: boolean;
  /** Uhrzeit der Zeile (ms seit Epoche). */
  at: number;
  /** Zeit bis zum ersten Ton (ms), nur bei gesprochenen Antworten. */
  latencyMs?: number;
  /** Geprüfte Belege des globalen Wissens (lva#325), nur bei Antworten. */
  sources?: VoiceSource[];
  /** Freie Modellantwort ohne Belege (nur Anzeige, nicht gesprochen). */
  ohneQuelle?: boolean;
  /** Gesprochen (Anruf) oder getippt; so steht es im gespeicherten Beitrag. */
  mode?: "typed" | "spoken";
  /** Kennung der Äußerung in der Engine (für spätere Korrekturen im Verlauf der KI). */
  turnId?: string;
  /** Ursprung der Antwort für das Vorlesen, bei Altzeilen die gespeicherte Eintragskennung. */
  stimme?: { conversationId: string | null; requestId: string };
  /** Der Text, wie ihn die Spracherkennung geliefert hat; bleibt bei Korrekturen stehen. */
  recognized?: string;
  /** Schon im Verlauf gespeichert (oder zum Speichern eingereiht). */
  persisted?: boolean;
  /** Dateien, die der Nutzer mitgeschickt hat (nur Name, Typ, Größe; kein Inhalt). */
  attachments?: HistoryAttachment[];
  /** Woher der Text einer Nutzerzeile stammt; fehlt nur bei Antworten. */
  herkunft?: Herkunft;
  /** Denkprozess vor dieser Antwort (nur in der laufenden Sitzung, nicht gespeichert). */
  denken?: Denkprozess;
  /**
   * Die Zeile ist das Ergebnis eines Auftrags (Kennung des Auftrags in der Engine): Quellen und spätere
   * Meldungen finden sie darüber, nicht über ihre Lage (nur in der laufenden Sitzung, nicht gespeichert).
   */
  auftragVon?: string;
}

/**
 * Ein Schritt der Denk-Anzeige: Ansage oder Überbrückung (Text, schon in der Sprache der App),
 * ein Werkzeug (Name) oder der Abruf eigener Inhalte (Zahl der Treffer).
 */
export type DenkSchritt =
  | { art: "text"; text: string }
  | { art: "sofort"; modell: string }
  /** Offener Auftrag: die ursprüngliche Frage, an der der Denker im Hintergrund weiterarbeitet. */
  | { art: "auftrag"; frage: string }
  | { art: "werkzeug"; name: string }
  | { art: "kontext"; treffer: number };

/** Denkprozess einer Antwort (nur Anzeige: nie gesprochen, nie gespeichert, nie an ein Modell). */
export interface Denkprozess {
  /** Äußerung, zu der der Prozess gehört; Schritte eines anderen Schritts werden verworfen. */
  turnId?: string;
  /** Beginn (ms seit Epoche). */
  seit: number;
  /** Dauer bis zur ersten Antwort (ms); fehlt, solange gedacht wird. */
  ms?: number;
  /** Der nächste Text ist der Sofort-Sprecher, der weiterspricht: die Anzeige endet damit nicht. */
  zwischen?: boolean;
  /** Der Sofort-Sprecher hat weitergesprochen; die Anzeige läuft unter seiner Zeile, bis der Denker liefert. */
  weiter?: boolean;
  schritte: DenkSchritt[];
  /** Gestreamter Denktext des Modells (Reasoning), höchstens `DENKTEXT_MAX` Zeichen. */
  gedanken?: string;
  /** Modell, das gedacht hat (bleibt nach der Antwort sichtbar). */
  modell?: string;
  /** Aufgeklappt: geht beim Übergang von der laufenden Anzeige an die Antwort mit. */
  offen?: boolean;
}

/** Höchstlänge des angezeigten Denktexts (Zeichen). */
export const DENKTEXT_MAX = 16_000;

/** Hängt Denktext an (bis `DENKTEXT_MAX`). */
export function denkText(d: Denkprozess, text: string): Denkprozess {
  const bisher = d.gedanken ?? "";
  if (bisher.length >= DENKTEXT_MAX) return d;
  return { ...d, gedanken: (bisher + text).slice(0, DENKTEXT_MAX) };
}

/** Hängt einen Schritt an; derselbe Schritt direkt hintereinander zählt einmal. */
export function denkSchritt(d: Denkprozess, s: DenkSchritt): Denkprozess {
  const last = d.schritte[d.schritte.length - 1];
  if (last && JSON.stringify(last) === JSON.stringify(s)) return d;
  return { ...d, schritte: [...d.schritte, s] };
}

/** Verbrauch des Gesprächs seit „Neues Gespräch“. */
export interface CallUsage {
  promptTokens: number;
  completionTokens: number;
  /** Alle Ledger-Ereignisse des Gesprächs. */
  usageEventIds: number[];
  /** Nur die Ereignisse von API-Aufrufen (Abo und lokal kosten nichts extra). */
  billableEventIds: number[];
  /** Anzahl Antworten je Abrechnungsart. */
  calls: { subscription: number; local: number; api: number };
  providerId: string | null;
  local: boolean;
}

const EMPTY_USAGE: CallUsage = {
  promptTokens: 0,
  completionTokens: 0,
  usageEventIds: [],
  billableEventIds: [],
  calls: { subscription: 0, local: 0, api: 0 },
  providerId: null,
  local: false,
};

/** Mikrofon offen (Anruf läuft oder startet gerade)? */
const callRunning = (state: CallState): boolean => state !== "idle";

/** Verbrauch einer weiteren Antwort zum Gesprächsverbrauch addieren. */
function addUsage(usage: CallUsage, u: CallUsageEvent): CallUsage {
  const ids =
    u.usage_event_ids ?? (u.usage_event_id != null ? [u.usage_event_id] : []);
  const subscription = SUBSCRIPTION_PROVIDERS.has(u.provider_id ?? "");
  const local = !subscription && u.local === true;
  const api = !subscription && !local;
  return {
    promptTokens: usage.promptTokens + (u.prompt_tokens ?? 0),
    completionTokens: usage.completionTokens + (u.completion_tokens ?? 0),
    usageEventIds: [...usage.usageEventIds, ...ids],
    billableEventIds: api
      ? [...usage.billableEventIds, ...ids]
      : usage.billableEventIds,
    calls: {
      subscription: usage.calls.subscription + (subscription ? 1 : 0),
      local: usage.calls.local + (local ? 1 : 0),
      api: usage.calls.api + (api ? 1 : 0),
    },
    providerId: u.provider_id ?? usage.providerId,
    local: u.local ?? usage.local,
  };
}

/** Gesprächsverbrauch aus den gespeicherten Antworten (Infozeile beim Öffnen). */
export function usageFromEntries(entries: StoredEntry[]): CallUsage {
  return entries.reduce((usage, e) => {
    const u = e.role === "assistant" ? usageFromExt(e.ext) : null;
    return u ? addUsage(usage, u) : usage;
  }, EMPTY_USAGE);
}

function lineFromEntry(e: StoredEntry, id: number): VoiceLine {
  return {
    id,
    role: e.role === "user" ? "user" : "assistant",
    text: e.text,
    final: true,
    interrupted: e.status === "interrupted",
    at: Date.parse(e.created_at) || Date.now(),
    mode: e.mode === "spoken" ? "spoken" : "typed",
    persisted: true,
    turnId: `entry-${e.id}`,
    stimme: { conversationId: e.conversation_id, requestId: `entry-${e.id}` },
    recognized: e.role === "user" ? e.text : undefined,
    ...(e.role === "user"
      ? { herkunft: e.untrusted || e.attachments?.length ? "app" : "selbst" }
      : {}),
  };
}

/**
 * Darf die Zeile jetzt bearbeitet werden? Nur die eigene gesprochene Zeile, und nur wenn weder
 * eine Antwort aussteht noch gerade gesprochen wird: sonst gehört der Text noch zu einem
 * laufenden Schritt der Engine.
 */
export function lineEditable(
  line: VoiceLine,
  state: CallState,
  textBusy: boolean,
): boolean {
  return (
    line.role === "user" &&
    line.mode === "spoken" &&
    !!line.turnId &&
    !textBusy &&
    (state === "idle" || state === "listening")
  );
}

function entryFromLine(
  line: VoiceLine,
  usage: CallUsageEvent | null,
  model: string | null,
): NewEntry | null {
  const text = line.text.slice(0, MAX_ENTRY_CHARS);
  if (!text.trim()) return null;
  const base: NewEntry = {
    role: line.role,
    mode: line.mode ?? "typed",
    text,
    status: line.interrupted ? "interrupted" : "complete",
    created_at: new Date(line.at).toISOString(),
    author_id: line.role === "user" ? LOCAL_USER_ID : VOICEBOT_ID,
  };
  if (line.role === "user")
    return {
      ...base,
      ...(line.attachments?.length ? { attachments: line.attachments } : {}),
      // Rust vermerkt damit dauerhaft am Gespräch, dass es Text der App enthält.
      ...(line.herkunft === "app" ? { untrusted: true } : {}),
    };
  return {
    ...base,
    triggered_by: LOCAL_USER_ID,
    ...(model ? { model: model.slice(0, 256) } : {}),
    ...(usage ? { ext: usageToExt(usage) } : {}),
  };
}

/** Gespeicherte Orchestrator-Einstellungen mit Vorgaben; Unbekanntes fällt auf die sichere Vorgabe. */
function normalizeOrchestration(
  stored: Partial<CallConfig["orchestration"]> | undefined,
): CallConfig["orchestration"] {
  const stufe = SOUVERAENITAET_STUFEN.find((s) => s === stored?.souveraenitaet);
  return {
    denkerModelId:
      typeof stored?.denkerModelId === "string" ? stored.denkerModelId : "",
    souveraenitaet: stufe ?? DEFAULT_ORCHESTRATION.souveraenitaet,
    useTools:
      typeof stored?.useTools === "boolean"
        ? stored.useTools
        : DEFAULT_ORCHESTRATION.useTools,
    ...(stored?.sofort === false ? { sofort: false } : {}),
    ...(typeof stored?.sofortModellId === "string" && stored.sofortModellId
      ? { sofortModellId: stored.sofortModellId }
      : {}),
  };
}

export function loadCallConfig(): CallConfig {
  try {
    const raw = window.localStorage.getItem(VOICE_CALL_CONFIG_KEY);
    if (!raw) return DEFAULT_CALL_CONFIG;
    const parsed = JSON.parse(raw) as Partial<CallConfig>;
    return {
      systemPrompt: parsed.systemPrompt?.trim() || DEFAULT_SYSTEM_PROMPT,
      turn: { ...DEFAULT_TURN_CONFIG, ...parsed.turn },
      orchestration: normalizeOrchestration(parsed.orchestration),
    };
  } catch {
    return DEFAULT_CALL_CONFIG;
  }
}

function saveCallConfig(config: CallConfig): void {
  try {
    window.localStorage.setItem(VOICE_CALL_CONFIG_KEY, JSON.stringify(config));
  } catch {
    /* nicht speichern ist verkraftbar */
  }
}

interface VoiceCallStore {
  config: CallConfig;
  /** Die Seite Sprachgespräch ist sichtbar (die Fußleiste zeigt dann „Gespräch“). */
  active: boolean;
  state: CallState;
  ready: CallReady | null;
  error: string | null;
  /** Werkzeug, das der Orchestrator gerade aufruft (Name), für die Statuszeile. */
  toolStatus: string | null;
  /** Hinweis des Orchestrators (z. B. Cloud-Modell bei „nur lokal“ gesperrt). */
  notice: Extract<CallStatus, { kind: "notice" }>["code"] | null;
  /** Laufender Denkprozess bis zur ersten Antwort (graue Denk-Anzeige unter der letzten Nachricht). */
  denken: Denkprozess | null;
  /**
   * Offener Auftrag: der Denkprozess eines Schritts, dessen Denker im Hintergrund weiterläuft, während der
   * Vordergrund etwas anderes tut (höchstens einer). Die Anzeige zeigt ihn, solange kein `denken` läuft.
   */
  auftrag: Denkprozess | null;
  metrics: TurnMetrics[];
  lines: VoiceLine[];
  usage: CallUsage;
  muted: boolean;
  /** Text-Antwort ohne Anruf wird gerade geholt. */
  textBusy: boolean;
  settingsOpen: boolean;
  settingsTab: VoiceSettingsTab;
  /** Gespeichertes Gespräch, das gerade offen ist; `null` bis zum ersten Beitrag. */
  conversationId: string | null;
  /**
   * Projekt des offenen Gesprächs (`scope.project_id` des gespeicherten Gesprächs); `null` in einem
   * gewöhnlichen Gespräch. Gesetzt nur durch `newProjectConversation` und beim Öffnen.
   */
  projectId: string | null;
  /** Stand der Auswahl im Projekt, den die Person gesehen hat (geht als `expectedStand` an das Tor). */
  projektStand: string | null;
  /** Hinweis aus dem Projektweg (Budgetstopp, Auswahl geändert, Verlauf zurückgesetzt …). */
  projektHinweis: ProjektHinweis | null;
  conversations: ConversationSummary[];
  /** Archivierte Gespräche in der Liste zeigen. */
  showArchived: boolean;
  /** Ein anderes Gespräch wird gerade geladen: Eingabe gesperrt. */
  switching: boolean;
  /**
   * Das Gespräch wird vor dem Ende der App gesichert: kein neuer Beitrag, kein Anruf, kein Wechsel, bis
   * `entsperren` es zurücknimmt.
   */
  sichert: boolean;
  /** Zählt abgeschickte Texte, auch solche, die noch nicht im Gespräch stehen. */
  angenommen: number;
  /** Frage zu nicht erkannten Aufnahmen; `null`: keine offen. */
  aufnahmenFrage: { anzahl: number; laeuft: boolean } | null;
  /** Frage beim Auflegen, weil ein Beitrag nicht gespeichert ist (lva#1376); `aufgelegt`: der Anruf ist schon zu Ende. */
  speichernFrage: { laeuft: boolean; aufgelegt: boolean } | null;
  /** Kennung der offenen Frage. Jede Antwort nennt sie: nach dem Ende ihrer Frage zählt sie nicht mehr. */
  frageNr: number;
  /** Letzter Fehler beim Speichern im Verlauf (getrennt von Gesprächsfehlern). */
  saveError: string | null;
  /**
   * Das feste Hauptgespräch: Tastenkürzel und Telefon in der Fußleiste sprechen immer hierhin.
   * `null` bis zum ersten Beitrag eines neuen Hauptgesprächs.
   */
  mainConversationId: string | null;
  /** Der laufende Anruf gehört zum Hauptgespräch (Tastenkürzel/Fußleiste): er überlebt das Verlassen der Seite. */
  mainCall: boolean;
  /**
   * Der Assistent an der Engine (lva#556): `gilt` ist der, mit dem das offene Gespräch läuft, `ausstehend` heißt, dass die
   * Auswahl eine andere ist und erst im nächsten neuen Gespräch gilt (ein spät geladener Assistent wechselt die Rolle nie
   * mitten im Gespräch). Ohne Engine: nichts ausstehend.
   */
  assistentStand: AssistentStand;

  setActive: (active: boolean) => void;
  setConfig: (update: (c: CallConfig) => CallConfig) => void;
  resetConfig: () => void;
  setMuted: (muted: boolean) => void;
  openSettings: (tab?: VoiceSettingsTab) => void;
  closeSettings: () => void;
  setSettingsTab: (tab: VoiceSettingsTab) => void;
  /** Wissensbereiche geändert: das Gespräch lädt Werkzeuge und Hinweis beim nächsten Schritt neu. */
  knowledgeChanged: () => void;
  startCall: () => Promise<void>;
  stopCall: () => Promise<void>;
  /**
   * `display`: was im Verlauf steht, wenn es vom gesendeten Text abweicht (Anhänge). `ersetzt`: Kennung des
   * Beitrags, den ein erneuter Versuch ersetzt; ohne sie ist auch derselbe Text ein neuer Beitrag.
   */
  sendText: (
    text: string,
    herkunft: Herkunft,
    display?: string,
    attachments?: HistoryAttachment[],
    ersetzt?: string,
  ) => Promise<void>;
  /**
   * Ein Text ist abgeschickt, sein Gespräch muss aber erst entstehen: bis zum Aufruf des Ergebnisses gilt das Gespräch
   * als nicht gesichert. Danach folgt `sendText` oder `frageAblegen`.
   */
  annehmen: () => () => void;
  /** Während des Sicherns: speichert die Frage als neues Gespräch im Projekt, ohne Antwort. Sonst `false`. */
  frageAblegen: (projectId: string, frage: string) => boolean;
  /**
   * Eigene erkannte Zeile verbessern: Anzeige, Verlauf (gespeicherter Beitrag, Kontext der KI)
   * und, nur bei eingeschaltetem Lernen, die Rückmeldung an die Spracherkennung.
   */
  editLine: (lineId: number, text: string) => Promise<void>;
  /** Leeres Gespräch; gespeichert wird erst beim ersten Beitrag. */
  newConversation: () => Promise<void>;
  /**
   * Wählt einen Assistenten (lva#556) und beginnt ein neues, leeres Gespräch: ein laufender Anruf endet, der Verlauf
   * bleibt als eigenes Gespräch gespeichert. Scheitert das Merken der Auswahl, ändert sich nichts (`false`).
   */
  assistentWechseln: (id: string) => Promise<boolean>;
  /**
   * Leeres Gespräch im Projekt. Es wird sofort angelegt, damit Rust die Bindung aus dem Speicher
   * kennt, bevor die erste Frage geht. `stand`: Stand der Auswahl, den die Person gerade sieht.
   */
  newProjectConversation: (
    projectId: string,
    stand: string | null,
    /**
     * Gilt der Auftrag noch? Geprüft, nachdem das Gespräch angelegt ist und bevor die Ansicht wechselt;
     * sonst wird das leere Gespräch wieder gelöscht und `null` geliefert (lva#826, Projektraum).
     */
    gueltig?: () => boolean,
  ) => Promise<{ id: string; raumGen: number } | null>;
  /** Die Person hat die aktuelle Auswahl gesehen (nach „Auswahl geändert“): der Hinweis verschwindet. */
  setProjektStand: (stand: string | null) => void;
  dismissProjektHinweis: () => void;
  loadConversations: () => Promise<void>;
  /** Gespeichertes Gespräch öffnen (beendet einen laufenden Anruf). */
  openConversation: (id: string) => Promise<void>;
  rename: (id: string, title: string) => Promise<void>;
  remove: (id: string) => Promise<void>;
  togglePin: (id: string) => Promise<void>;
  archive: (id: string, archived?: boolean) => Promise<void>;
  setShowArchived: (show: boolean) => Promise<void>;
  /** Laufende Text-Antwort abbrechen (Stopp-Knopf). */
  stopText: () => void;
  /** Denkprozess (laufend oder an einer Antwort, erkannt an `seit`) auf- oder zuklappen. */
  denkOffen: (seit: number, offen: boolean) => void;
  /** Modell des laufenden Denkprozesses festhalten (bleibt an der Antwort). */
  denkModell: (modell: string) => void;
  /** Seite verlassen: Anruf beenden, Verlauf bleibt. */
  leave: () => Promise<void>;
  /**
   * Vor dem Ende der App (`quitGuard.ts`): sperrt das Gespräch, wartet auf laufende Erkennungen und speichert Offenes.
   * `true` heißt, es ist alles gespeichert; spätestens nach `BEENDEN_FRIST_MS` gilt es als gescheitert. Aufgelegt wird
   * nicht. Danach folgt `gesichertAuflegen` oder `entsperren`.
   */
  sichern: () => Promise<boolean>;
  /** Legt auf, wenn weiterhin alles gesichert ist; die Sperre bleibt. Sonst `false`, und der Anruf läuft weiter. */
  gesichertAuflegen: () => boolean;
  /** Die App bleibt offen: Sperre aufheben, der Anruf geht weiter. Fragt nach nicht erkannten Aufnahmen. */
  entsperren: () => void;
  /** Nicht erkannte Aufnahmen noch einmal erkennen; was gelingt, steht danach im Gespräch, aus dem es stammt. */
  aufnahmenErkennen: (frageNr: number) => Promise<void>;
  /** Nicht erkannte Aufnahmen ausdrücklich verwerfen. */
  aufnahmenVerwerfen: (frageNr: number) => void;
  /** Die Frage schließen, die Aufnahmen bleiben. */
  aufnahmenZurueck: (frageNr: number) => void;
  /** Nicht Gespeichertes noch einmal speichern; gelingt es, geht das Auflegen weiter. */
  speichernErneut: (frageNr: number) => Promise<void>;
  /** Ausdrücklich ohne Sichern auflegen. Der Beitrag bleibt vorgemerkt, solange die App läuft. */
  speichernTrotzdem: (frageNr: number) => void;
  /** Die Frage schließen, der Anruf läuft weiter. */
  speichernZurueck: (frageNr: number) => void;
  /**
   * Tastenkürzel bzw. Telefon in der Fußleiste: läuft ein Anruf im Hauptgespräch, endet er;
   * sonst wechselt es ins Hauptgespräch (ein anderer Anruf endet vorher) und startet dort.
   * Nie in ein anderes Gespräch.
   */
  toggleMainCall: () => Promise<void>;
  /** Neues Hauptgespräch: das nächste Tastenkürzel beginnt ein frisches Gespräch. */
  newMainConversation: () => Promise<void>;
}

/** Pegel des Mikrofons je Bild für die Wellenanzeige (ohne Zustandsänderung). */
const levelListeners = new Set<(level: number) => void>();

export function subscribeCallLevel(fn: (level: number) => void): () => void {
  levelListeners.add(fn);
  return () => levelListeners.delete(fn);
}

let engine: VoiceCallEngine | null = null;
let lineId = 0;
/** Zählt Text-Anfragen, damit nur die jüngste `textBusy` zurücksetzt. */
let textRun = 0;
/** `toggleMainCall` läuft gerade (Tastenkürzel oder Telefon). */
let toggling = false;
/** Zählt Besuche der Seite: ein spätes `leave()` (StrictMode, schneller Rückweg) darf einen neuen Besuch nicht abmelden. */
let visit = 0;
/**
 * Ziel der Beiträge: das Gespräch, dem neue Zeilen gehören. Eingereihte Speicher-
 * aufträge halten ihr Ziel fest, damit ein Wechsel sie nicht ins falsche Gespräch
 * schreibt; `id` bleibt `null`, bis der erste Beitrag das Gespräch anlegt.
 */
interface Target {
  id: string | null;
  /** Das Gespräch trägt schon einen Titel aus der ersten Nutzernachricht (oder einen eigenen). */
  titled: boolean;
  /** Zeile, aus der der Titel stammt: wird sie weitergesprochen, zieht er nach. */
  titelVon?: number;
  /** Das Hauptgespräch: beim Anlegen wird seine Kennung gemerkt, der KI-Kontext bleibt kompakt. */
  main?: boolean;
  /** Projekt, in dem das Gespräch angelegt wird. */
  projectId?: string;
}
/** Titel, mit dem der Kern leere Gespräche anlegt. */
const DEFAULT_TITLE = "Neues Gespräch";
let target: Target = { id: null, titled: false };
/** Speicheraufträge laufen nacheinander: Reihenfolge und „erst anlegen, dann anhängen“. */
let persistChain: Promise<void> = Promise.resolve();
/** Verbrauch der laufenden Antwort, bis ihr Beitrag gespeichert wird. */
let pendingUsage: CallUsageEvent | null = null;
/** Die nächste Nutzerzeile ist getippt (sonst gesprochen). */
let typedNext = false;
/** Dateien der nächsten Nutzerzeile (wie `typedNext`). */
let attachmentsNext: HistoryAttachment[] | undefined;
/** Herkunft der nächsten Nutzerzeile (wie `typedNext`); Gesprochenes ist selbst eingegeben. */
let herkunftNext: Herkunft = "selbst";
/** Kennung des gespeicherten Beitrags je Zeile, für spätere Änderungen (Unterbrechen). */
const entryIds = new Map<number, string>();
/** Zählt Wechsel des Gesprächs: ein spätes Laden eines alten Wechsels wird verworfen. */
let openRun = 0;
/** Zählt Listenabfragen: nur die jüngste Antwort darf die Liste setzen. */
let listRun = 0;
/**
 * Was noch nicht in der Datenbank steht, je Zeile und in Reihenfolge. Ein Auftrag bleibt hier, bis er gelungen ist,
 * auch wenn die Person das Gespräch inzwischen gewechselt hat (lva#1355).
 */
interface Auftrag {
  t: Target;
  /** Neuer Beitrag, noch nicht angehängt. */
  entry?: NewEntry;
  /** Neue Fassung eines angehängten Beitrags. */
  update?: { text: string; status: "complete" | "interrupted" };
  /** Gescheiterte Versuche von selbst und der letzte Fehler. */
  versuche: number;
  fehler?: string;
}
const ausstand = new Map<number, Auftrag>();
/** Nach einem Fehler von selbst noch einmal versuchen. */
const NEUVERSUCH_MS = 5000;
/** So oft höchstens; danach stößt erst der nächste Beitrag einen Versuch an (manches lehnt der Kern dauerhaft ab). */
const MAX_VERSUCHE = 3;
let neuversuch: ReturnType<typeof setTimeout> | undefined;
/** So lange darf das Laden eines Gesprächs dauern: es steht in der Speicherkette und hielte sonst jedes Speichern auf. */
const LADEFRIST_MS = 15_000;
/** So lange wartet das Ende der App auf das Gespräch: kürzer als die Frist der KI-Notizen (8 s) und des Kerns (10 s). */
const BEENDEN_FRIST_MS = 7000;

/** Gesprochenes, dessen Erkennung gescheitert ist: nur im Arbeitsspeicher, bis es erkannt oder verworfen ist. */
interface OffeneAufnahme extends Aufnahme {
  /** Das Gespräch, in dem es gesagt wurde. */
  t: Target;
  at: number;
  /** Die Zeile, die das Erkannte ersetzt, mit ihrem Text von damals (danach geändert: nicht ersetzen). */
  zeile?: { id: number; text: string; geaendert?: boolean };
}
let aufnahmen: OffeneAufnahme[] = [];
/**
 * Sätze, deren Erkennung den Abschluss eines Gesprächs überdauert hat. Nach Ablauf der Frist steht ihr Ton zugleich in
 * `aufnahmen`: Erkennung und Wiederholung laufen dann nebeneinander, der erste Erfolg zählt (`erledigt`).
 */
interface OffenerSatz {
  a: OffeneAufnahme;
  ende: (text: string | null) => void;
  /** Die Wiederholung war schneller oder der Ton ist verworfen: das Ergebnis der Erkennung zählt nicht mehr. */
  erledigt: () => void;
}
const saetze = new Set<OffenerSatz>();
/** Zu welchem Gespräch die Frage nach nicht erkannten Aufnahmen gehört; `undefined`: zu allen (Ende der App). */
let frageZiel: Target | undefined;
type Antwort = "geklaert" | "trotzdem" | "zurueck";
/** Wer die Antwort auf die offene Frage abwartet (Auflegen). */
let nachFrage: ((antwort: Antwort) => void) | null = null;
/** Zählt beendete Anrufe: ein Text, der davor abgeschickt wurde, löst danach keine Antwort mehr aus. */
let abgaenge = 0;
/** Zählt Sicherungen: eine zurückgenommene oder überholte darf nichts mehr melden. */
let sicherung = 0;
/** Angenommene Texte, die noch nicht im Gespräch stehen (Assistent lädt, Projektgespräch wird angelegt). */
const annahmen = new Map<Promise<void>, Target | null>();
/** Merkt einen angenommenen Text vor; `t` ist sein Gespräch, falls es schon eines gibt. Das Ergebnis meldet ihn ab. */
const vormerken = (t: Target | null): (() => void) => {
  let fertig!: () => void;
  const annahme = new Promise<void>((r) => (fertig = r));
  annahmen.set(annahme, t);
  return () => {
    annahmen.delete(annahme);
    fertig();
  };
};
/** Ist es dasselbe Gespräch? */
const gleich = (a: Target | null, b: Target): boolean =>
  a === b || (!!a && a.id !== null && a.id === b.id);
/** Wartet auf `arbeit`, höchstens `BEENDEN_FRIST_MS`; `null` nach Ablauf. */
const mitFrist = async <T>(
  arbeit: Promise<T>,
): Promise<T | null> => {
  let frist: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      arbeit,
      new Promise<null>((r) => {
        frist = setTimeout(() => r(null), BEENDEN_FRIST_MS);
      }),
    ]);
  } finally {
    clearTimeout(frist);
  }
};
/** Wer das Ende der Sperre abwartet (Verlassen der Seite). */
let nachSperre: (() => void)[] = [];

let letzteZeit = 0;
/** Zeit einer neuen Zeile, nie zweimal dieselbe: die Datenbank ordnet danach, auch nach einem späten Nachholen. */
const zeilenZeit = (): number =>
  (letzteZeit = Math.max(Date.now(), letzteZeit + 1));

/** Der Assistent, der an der Engine anliegt (`wirkungSignatur`), damit ein unverändertes Neuladen sie nicht anfasst. */
let engineAssistent = "";

export const useVoiceCallStore = create<VoiceCallStore>()((set, get) => {
  const gespraechAnlegen = async (t: Target, title: string | null) => {
    if (t.id) return;
    const created = await invoke<ConversationRecord>("conversation_create", {
      title,
      ...(t.projectId ? { projectId: t.projectId } : {}),
    });
    t.id = created.id;
    t.titled = title !== null;
    if (t.main) {
      saveMainConversationId(created.id);
      set({ mainConversationId: created.id });
    }
    if (target === t) set({ conversationId: created.id });
  };

  const getEngine = (): VoiceCallEngine => {
    if (engine) return engine;
    engine = new VoiceCallEngine(
      {
        // Endet der Anruf (auch durch einen Fehler), gehört kein Anruf mehr zum Hauptgespräch.
        onState: (state) => {
          if (state !== "idle") {
            set({ state });
            return;
          }
          // Endet ein Hauptgespräch (auch durch einen Fehler), die letzte Zeile mitspeichern.
          const wasMain = get().mainCall;
          set({ state, mainCall: false, denken: null, auftrag: null });
          if (wasMain) flushLines();
        },
        // Der Pegel läuft am Store vorbei: 50 Bilder je Sekunde gehören nicht in den Zustand.
        onLevel: (level) => levelListeners.forEach((fn) => fn(level)),
        onUser: (text, turnId, ersetzt) => {
          const mode = typedNext ? "typed" : "spoken";
          const attachments = attachmentsNext;
          const herkunft = herkunftNext;
          typedNext = false;
          attachmentsNext = undefined;
          herkunftNext = "selbst";
          set({ notice: null, toolStatus: null, projektHinweis: null });
          const kept = [...get().lines];
          while (
            kept.length &&
            kept[kept.length - 1].role === "assistant" &&
            !kept[kept.length - 1].final
          )
            kept.pop();
          // Nur ein ausdrücklich ersetzter Beitrag verschwindet (lva#1355), und nur der letzte. Zeile, Zeit, Anhänge
          // und Herkunft (gesprochen oder getippt) bleiben, wie sie gespeichert sind; neu sind Text und Kennung.
          const i = kept.map((l) => l.role).lastIndexOf("user");
          const alt = ersetzt && kept[i]?.turnId === ersetzt ? kept[i] : null;
          if (alt) {
            kept[i] = {
              ...alt,
              text,
              turnId,
              recognized: mode === "typed" ? alt.recognized : text,
            };
            if (text !== alt.text) enqueueUpdate(alt.id, text, "complete");
          } else
            kept.push({
              id: lineId++,
              role: "user",
              text,
              at: zeilenZeit(),
              mode,
              attachments,
              herkunft,
              turnId,
              recognized: text,
            });
          set({ lines: kept });
          flushLines();
        },
        onBeitragEnde: (turnId) => {
          set((s) => {
            const i = s.lines.findIndex(
              (l) => l.role === "user" && l.turnId === turnId,
            );
            if (i < 0) return {};
            const danach = s.lines[i + 1];
            if (danach?.role !== "assistant" || danach.final) return {};
            return { lines: s.lines.filter((l) => l !== danach) };
          });
        },
        onAssistant: (text, final, interrupted, auftragVon, stimme) => {
          const last = get().lines[get().lines.length - 1];
          if (
            final &&
            interrupted &&
            last?.role === "assistant" &&
            last.final &&
            !last.interrupted
          ) {
            // Schon vollständig angezeigt und gespeichert, dann beim Sprechen
            // unterbrochen: dieselbe Sprechblase, derselbe Beitrag.
            set((s) => ({
              lines: s.lines.map((l) =>
                l.id === last.id ? { ...l, text, interrupted: true } : l,
              ),
            }));
            enqueueUpdate(last.id, text, "interrupted");
            return;
          }
          // Mit dem ersten Text endet die Denk-Anzeige; der Denkprozess hängt an der Antwort. Spricht
          // der Sofort-Sprecher nur weiter, läuft sie unter seiner Zeile weiter, bis der Denker liefert.
          const live = get().denken;
          if (live?.zwischen && !final && text.trim())
            set({ denken: { ...live, zwischen: false, weiter: true } });
          const denken =
            live && !(live.zwischen && !final) && (text.trim() || final)
              ? {
                  ...live,
                  zwischen: false,
                  weiter: false,
                  ms: Date.now() - live.seit,
                }
              : undefined;
          if (denken) set({ denken: null });
          set((s) => {
            const l = s.lines;
            const last = l[l.length - 1];
            if (last && last.role === "assistant" && !last.final) {
              return {
                lines: [
                  ...l.slice(0, -1),
                  {
                    ...last,
                    text,
                    final,
                    interrupted,
                    ...(stimme ? { stimme } : {}),
                    ...(auftragVon ? { auftragVon } : {}),
                    ...(denken ? { denken } : {}),
                  },
                ],
              };
            }
            return {
              lines: [
                ...l,
                {
                  id: lineId++,
                  role: "assistant",
                  text,
                  final,
                  interrupted,
                  at: zeilenZeit(),
                  mode: callRunning(s.state) ? "spoken" : "typed",
                  ...(stimme ? { stimme } : {}),
                  ...(auftragVon ? { auftragVon } : {}),
                  ...(denken ? { denken } : {}),
                },
              ],
            };
          });
          if (final) flushLines();
        },
        onMetrics: (m) =>
          set((s) => {
            const lines = [...s.lines];
            for (let i = lines.length - 1; i >= 0; i--) {
              if (lines[i].role !== "assistant") continue;
              if (lines[i].latencyMs === undefined)
                lines[i] = { ...lines[i], latencyMs: m.firstSoundMs };
              break;
            }
            return { lines, metrics: [...s.metrics.slice(-19), m] };
          }),
        // Ein durch eine Ergänzung ersetzter Schritt hinterlässt keine Messung (lva#485).
        onMetricsVerwerfen: (turnId) =>
          set((s) => ({
            metrics: s.metrics.filter((m) => m.turnId !== turnId),
          })),
        // Das Ergebnis eines Auftrags findet seine Zeile über `auftragVon` (stabile Kennung), nicht über ihre Lage.
        onCitations: (turnId, hits, nachgereicht, ohneQuelle) =>
          set((s) => {
            const lines = mitQuellen(s.lines, turnId, hits, nachgereicht, ohneQuelle);
            return lines ? { lines } : {};
          }),
        onError: (error) => set({ error, denken: null }),
        projekt: (): ProjektBindung | null => {
          const id = get().projectId;
          return id ? { id, stand: get().projektStand } : null;
        },
        onProjekt: (h) =>
          set((s) => {
            // Ein offener Auftrag darf den Hinweis eines neueren Beitrags nicht ersetzen.
            const letzte = [...s.lines].reverse().find((l) => l.role === "user");
            if (h.turnId && letzte?.turnId !== h.turnId) return {};
            return { projektHinweis: zusammen(s.projektHinweis, {
              ...h, conversationId: s.conversationId,
            }) };
          }),
        onVerwerfen: () =>
          set((s) => {
            const last = s.lines[s.lines.length - 1];
            if (!last || last.role !== "assistant" || last.final)
              return { denken: null };
            return { lines: s.lines.slice(0, -1), denken: null };
          }),
        conversationId: async () => {
          // Auch vor dem ersten Modelllauf braucht die Stimme eine gespeicherte
          // Bindung, selbst wenn das Speichern des Beitrags eben gescheitert ist.
          const t = target;
          if (!t.id && !get().projectId && get().lines.some((l) => l.role === "user")) {
            persistChain = persistChain.then(async () => {
              if (target !== t) return;
              try {
                await gespraechAnlegen(t, null);
              } catch (e) {
                set({ saveError: String(e) });
              }
            });
          }
          await persistChain;
          return target === t ? t.id : null;
        },
        onStatus: (status, auftrag) => {
          // Werkzeug des Denkers im Hintergrund: nur ein Schritt seiner Anzeige, nie die Statuszeile des
          // Vordergrunds.
          if (auftrag) {
            if (status?.kind === "tool")
              set((s) => ({
                auftrag: s.auftrag
                  ? denkSchritt(s.auftrag, {
                      art: "werkzeug",
                      name: status.tool,
                    })
                  : null,
              }));
            return;
          }
          if (status === null) set({ toolStatus: null });
          else if (status.kind === "tool")
            set((s) => ({
              toolStatus: status.tool,
              denken: s.denken
                ? denkSchritt(s.denken, { art: "werkzeug", name: status.tool })
                : null,
            }));
          else set({ notice: status.code });
        },
        onDenken: (e) => {
          if (e.art === "start") {
            set({
              denken: { turnId: e.turnId, seit: Date.now(), schritte: [] },
            });
            return;
          }
          if (e.art === "zwischen") {
            set((s) =>
              s.denken ? { denken: { ...s.denken, zwischen: true } } : {},
            );
            return;
          }
          if (e.art === "auftrag") {
            // Der Denker läuft ohne Vordergrund weiter: seine Anzeige wechselt in den Hintergrund, die Frage
            // bleibt stehen.
            set((s) => {
              let lines = s.lines;
              // Der Prozess ist die laufende Anzeige oder, hat der Denker schon geliefert (noch nichts
              // zu hören), schon an die Antwortzeile gewandert: dann von dort zurückholen.
              let prozess =
                s.denken?.turnId === e.turnId ? s.denken : undefined;
              const i = lines.length - 1;
              if (
                !prozess &&
                lines[i]?.role === "assistant" &&
                lines[i].denken?.turnId === e.turnId
              ) {
                prozess = lines[i].denken;
                lines = lines.map((l, j) =>
                  j === i ? { ...l, denken: undefined } : l,
                );
              }
              if (!prozess) return { lines };
              return {
                lines,
                denken: s.denken?.turnId === e.turnId ? null : s.denken,
                auftrag: denkSchritt(
                  { ...prozess, ms: undefined, zwischen: false, weiter: false },
                  { art: "auftrag", frage: e.frage },
                ),
              };
            });
            return;
          }
          if (e.art === "vordergrund") {
            // Der Auftrag wird nachgereicht: seine Anzeige ist wieder die des Vordergrunds und hängt gleich
            // an der Antwortzeile.
            set((s) =>
              s.auftrag?.turnId === e.turnId && !s.denken
                ? { denken: s.auftrag, auftrag: null }
                : {},
            );
            return;
          }
          if (e.art === "ende") {
            set((s) => ({
              ...(s.denken?.turnId === e.turnId ? { denken: null } : {}),
              ...(s.auftrag?.turnId === e.turnId ? { auftrag: null } : {}),
            }));
            return;
          }
          if (e.art === "gedanke") {
            // Denktext läuft auch nach der ersten Antwortzeile weiter (Werkzeugrunden): dann an den
            // Denkprozess der letzten Antwort. Mit `turnId` eines offenen Auftrags: an dessen Anzeige.
            set((s) => {
              if (e.turnId && s.auftrag?.turnId === e.turnId)
                return { auftrag: denkText(s.auftrag, e.text) };
              if (s.denken) return { denken: denkText(s.denken, e.text) };
              const i = s.lines.length - 1;
              const last = s.lines[i];
              if (!last || last.role !== "assistant" || !last.denken) return {};
              const lines = [...s.lines];
              lines[i] = { ...last, denken: denkText(last.denken, e.text) };
              return { lines };
            });
            return;
          }
          const schritt: DenkSchritt =
            e.art === "sofort"
              ? { art: "sofort", modell: e.modell }
              : { art: "text", text: e.text };
          set((s) => {
            if (
              e.art === "schritt" &&
              e.turnId &&
              s.auftrag?.turnId === e.turnId
            )
              return { auftrag: denkSchritt(s.auftrag, schritt) };
            return s.denken ? { denken: denkSchritt(s.denken, schritt) } : {};
          });
        },
        onContextTiming: (turnId, _retrieveMs, _promptMs, hits) =>
          set((s) =>
            s.denken && s.denken.turnId === turnId && hits > 0
              ? {
                  denken: denkSchritt(s.denken, {
                    art: "kontext",
                    treffer: hits,
                  }),
                }
              : {},
          ),
        onUsage: (u: CallUsageEvent) => {
          pendingUsage = mergeUsage(pendingUsage, u);
          set((s) => ({ usage: addUsage(s.usage, u) }));
        },
        onAssistentStand: (assistentStand) => set({ assistentStand }),
        onAufnahmeOffen: (a) => void aufnahmen.push(offeneAufnahme(a)),
        onSatzOffen: (aufnahme, ueberholen) => {
          const a = offeneAufnahme(aufnahme);
          const fertig = vormerken(a.t);
          const satz: OffenerSatz = {
            a,
            ende: (text) => {
              if (!saetze.delete(satz)) return;
              const uebrig = aufnahmen.filter((x) => x !== a);
              aufnahmen = text === null ? [...uebrig, a] : uebrig;
              if (text) aufnahmeUebernehmen(a, text);
              fertig();
              frageNachfuehren();
            },
            erledigt: () => {
              if (!saetze.delete(satz)) return;
              ueberholen();
              fertig();
            },
          };
          saetze.add(satz);
          return satz.ende;
        },
      },
      get().config,
    );
    engine.setMuted(get().muted);
    // Der gewählte Assistent gilt von Anfang an; „Alles“ ist kein Eingriff.
    engineAssistent = wirkungSignatur(useAssistentStore.getState().assistenten);
    const wirkung = aktuelleWirkung();
    if (wirkung) engine.setAssistent(wirkung);
    if (import.meta.env.DEV)
      (window as unknown as { __voiceCallEngine?: unknown }).__voiceCallEngine =
        engine;
    return engine;
  };

  const loadConversations = async (): Promise<void> => {
    const run = ++listRun;
    try {
      const list = await invoke<ConversationSummary[]>("conversations_list", {
        includeArchived: get().showArchived,
      });
      if (run !== listRun) return;
      set({ conversations: Array.isArray(list) ? list : [] });
    } catch {
      /* ohne Liste bleibt die alte stehen; das Gespräch selbst läuft weiter */
    }
  };

  /** Hängt den Beitrag an und legt das Gespräch beim ersten an. */
  const anhaengen = async (
    lineKey: number,
    t: Target,
    entry: NewEntry,
  ): Promise<void> => {
    if (!t.id) {
      const title = entry.role === "user" ? deriveTitle(entry.text) : null;
      await gespraechAnlegen(t, title);
      if (t.titled) t.titelVon = lineKey;
    }
    const stored = await invoke<{ id?: string } | null>(
      "conversation_append_entry",
      { conversationId: t.id, entry },
    );
    if (stored?.id) entryIds.set(lineKey, stored.id);
    set((s) => ({
      lines: s.lines.map((l) =>
        l.id === lineKey
          ? {
              ...l,
              persisted: true,
              ...(l.role === "assistant" &&
              !l.stimme?.conversationId &&
              stored?.id
                ? {
                    stimme: {
                      conversationId: t.id,
                      requestId: `entry-${stored.id}`,
                    },
                  }
                : {}),
            }
          : l,
      ),
    }));
    const title =
      !t.titled && entry.role === "user" ? deriveTitle(entry.text) : null;
    if (title) {
      // Nur der Titel: scheitert er, versucht es der nächste Beitrag.
      await invoke("conversation_update", { id: t.id, title }).then(
        () => {
          t.titled = true;
          t.titelVon = lineKey;
        },
        () => undefined,
      );
    }
  };

  /**
   * Arbeitet den Ausstand ab. Scheitert ein Auftrag, bleibt er stehen; der nächste Versuch kommt mit dem nächsten
   * Beitrag oder von selbst (`vonSelbst`, je Auftrag bis `MAX_VERSUCHE`). Spätere Beiträge hält er nicht auf:
   * geordnet wird nach `created_at`.
   */
  const speichern = (vonSelbst = false): void => {
    clearTimeout(neuversuch);
    neuversuch = undefined;
    persistChain = persistChain.then(async () => {
      if (ausstand.size === 0) return;
      let fehler: string | null = null;
      let geschrieben = false;
      for (const [lineKey, a] of [...ausstand]) {
        if (ausstand.get(lineKey) !== a) continue;
        if (vonSelbst && a.versuche >= MAX_VERSUCHE) continue;
        try {
          if (a.entry) {
            await anhaengen(lineKey, a.t, a.entry);
            a.entry = undefined;
            geschrieben = true;
          }
          // Während des Schreibens kann schon die nächste Fassung kommen.
          while (a.update) {
            const u = a.update;
            const id = entryIds.get(lineKey);
            if (id) await invoke("conversation_update_entry", { id, ...u });
            const title =
              a.t.titelVon === lineKey ? deriveTitle(u.text) : null;
            if (title)
              await invoke("conversation_update", { id: a.t.id, title }).catch(
                () => undefined,
              );
            if (a.update === u) a.update = undefined;
            geschrieben = true;
          }
          ausstand.delete(lineKey);
        } catch (e) {
          fehler = String(e);
          a.fehler = fehler;
          if (vonSelbst) a.versuche++;
          // Gelöschtes Gespräch oder gelöschter Beitrag: von selbst hilft kein weiterer Versuch. Der Text ist trotzdem
          // nicht gespeichert und bleibt offen; nur `remove` gibt ihn auf.
          if (fehler.includes("gibt es nicht (mehr)"))
            a.versuche = MAX_VERSUCHE;
        }
      }
      const offen = [...ausstand.values()].filter((a) => a.fehler);
      // Was `remove` inzwischen aufgegeben hat, meldet keinen Fehler mehr.
      set({
        saveError: offen.length > 0 ? (fehler ?? offen[0].fehler ?? null) : null,
      });
      if (offen.some((a) => a.versuche < MAX_VERSUCHE))
        neuversuch ??= setTimeout(() => speichern(true), NEUVERSUCH_MS);
      // Die Liste hält den nächsten Schritt nicht auf.
      if (geschrieben) void loadConversations();
    });
  };

  /** Neue Fassung einer Zeile speichern; ist sie noch gar nicht eingereiht, nimmt das Speichern den Text ohnehin mit. */
  const enqueueUpdate = (
    lineKey: number,
    text: string,
    status: "complete" | "interrupted",
    t: Target = target,
  ): void => {
    if (!text.trim()) return;
    let a = ausstand.get(lineKey);
    if (!a) {
      if (!entryIds.has(lineKey)) return;
      ausstand.set(lineKey, (a = { t, versuche: 0 }));
    }
    a.update = { text: text.slice(0, MAX_ENTRY_CHARS), status };
    speichern();
  };

  /**
   * Alle Zeilen, die noch nicht gespeichert sind, in Reihenfolge einreihen: Beiträge des Nutzers sofort (lva#1355;
   * wird einer weitergesprochen, ändert `enqueueUpdate` ihn), Antworten, sobald sie fertig sind.
   */
  const flushLines = (): void => {
    const due = get().lines.filter(
      (l) =>
        !l.persisted && !ausstand.has(l.id) && (l.final || l.role === "user"),
    );
    const model = get().ready?.llm ?? null;
    for (const line of due) {
      const entry = entryFromLine(
        line,
        line.role === "assistant" ? pendingUsage : null,
        model,
      );
      if (line.role === "assistant") pendingUsage = null;
      if (entry) ausstand.set(line.id, { t: target, entry, versuche: 0 });
    }
    if (ausstand.size > 0) speichern();
  };

  /** Ein Beitrag ohne Antwort, in dem Gespräch, zu dem er gehört, auch wenn ein anderes offen ist. */
  const beitragOhneAntwort = (
    t: Target,
    zeile: Pick<VoiceLine, "text" | "at" | "mode" | "attachments" | "herkunft">,
  ): void => {
    const line: VoiceLine = { ...zeile, id: lineId++, role: "user" };
    if (gleich(t, target)) {
      line.turnId = `beitrag-${line.id}`;
      line.recognized = line.text;
      set((s) => {
        const i = s.lines.findIndex((l) => l.at > line.at);
        const lines = [...s.lines];
        lines.splice(i < 0 ? lines.length : i, 0, line);
        return { lines };
      });
      flushLines();
      return;
    }
    const entry = entryFromLine(line, null, null);
    if (entry) ausstand.set(line.id, { t, entry, versuche: 0 });
    speichern();
  };

  /** Der Ton einer Äußerung mit dem Gespräch, in dem sie gerade gesagt wurde. */
  const offeneAufnahme = (a: Aufnahme): OffeneAufnahme => {
    const alt = a.ersetzt && get().lines.find((l) => l.turnId === a.ersetzt);
    return {
      ...a,
      t: target,
      at: zeilenZeit(),
      zeile: alt ? { id: alt.id, text: alt.text } : undefined,
    };
  };

  /** Eine Wiederholung oder das Verwerfen hat über diese Aufnahme entschieden. */
  const aufnahmeErledigt = (a: OffeneAufnahme): void => {
    aufnahmen = aufnahmen.filter((x) => x !== a);
    for (const s of [...saetze]) if (s.a === a) s.erledigt();
  };

  /** Ein spätes Ergebnis hat eine Aufnahme erledigt, nach der die App gerade fragt. */
  const frageNachfuehren = (): void => {
    const frage = get().aufnahmenFrage;
    if (!frage) return;
    const anzahl = aufnahmenVon(frageZiel).length;
    if (anzahl > 0) set({ aufnahmenFrage: { ...frage, anzahl } });
    else frageSchliessen("geklaert");
  };

  /**
   * Die Frist ist abgelaufen: der Ton jedes Satzes, der noch erkannt wird (mit `t` nur dieses Gesprächs), lässt sich
   * wiederholen oder verwerfen.
   */
  const saetzeAblegen = (t?: Target): void => {
    for (const { a } of saetze)
      if (!aufnahmen.includes(a) && (!t || gleich(a.t, t))) aufnahmen.push(a);
  };

  /** Nachträglich Erkanntes übernehmen: es ersetzt die Zeile, die sein Ton mit abdeckt, sonst wird es ein Beitrag. */
  const aufnahmeUebernehmen = (a: OffeneAufnahme, text: string): void => {
    const alt = a.zeile;
    const eintrag = alt && entryIds.get(alt.id);
    const zeile =
      alt &&
      get().lines.find(
        (l) =>
          l.id === alt.id || (eintrag && entryIds.get(l.id) === eintrag),
      );
    if (alt && !zeile && eintrag && !alt.geaendert && !gleich(a.t, target)) {
      // Sein Gespräch ist gerade nicht offen: die Zeile steht nur noch im Speicher.
      enqueueUpdate(alt.id, text, "complete", a.t);
      return;
    }
    if (!zeile || zeile.text !== alt.text) {
      beitragOhneAntwort(a.t, {
        text,
        at: a.at,
        mode: "spoken",
        herkunft: "selbst",
      });
      return;
    }
    set((s) => ({
      lines: s.lines.map((l) =>
        l === zeile ? { ...l, text, recognized: text } : l,
      ),
    }));
    enqueueUpdate(zeile.id, text, "complete");
  };

  /** Nicht erkannte Aufnahmen, mit `t` nur die dieses Gesprächs. */
  const aufnahmenVon = (t?: Target): OffeneAufnahme[] =>
    aufnahmen.filter((a) => !t || gleich(a.t, t));

  /** Ist alles Gesagte und Abgeschickte gespeichert? Mit `t` nur, was zu diesem Gespräch gehört. */
  const allesGesichert = (t?: Target): boolean =>
    aufnahmenVon(t).length === 0 &&
    !engine?.erkennungOffen &&
    ![...annahmen.values()].some((a) => !t || gleich(a, t)) &&
    ![...ausstand.values()].some((a) => !t || gleich(a.t, t));

  /** Wartet auf angenommene Texte (mit `t` nur dieses Gesprächs), damit sie gleich mitgespeichert werden. */
  const annahmenAbwarten = async (t?: Target): Promise<void> => {
    const offen = [...annahmen]
      .filter(([, a]) => !t || gleich(a, t))
      .map(([p]) => p);
    if (offen.length === 0) return;
    await Promise.allSettled(offen);
    // Der angenommene Text kommt gleich danach.
    await new Promise((r) => setTimeout(r));
  };

  /**
   * Der gemeinsame Abschluss vor dem Ende der App und vor dem Auflegen: kein neuer Ton, keine neue Antwort; laufende
   * Erkennungen und angenommene Texte werden abgewartet und gespeichert. `true`: es ist alles gespeichert. Mit `t`
   * zählt nur dieses Gespräch. Der Aufrufer hat gesperrt (`sichert`) und `nr` vergeben.
   */
  const abschluss = async (nr: number, t?: Target): Promise<boolean> => {
    if (get().textBusy) get().stopText();
    const ton = engine?.abschliessen();
    flushLines();
    const alles = async (): Promise<boolean> => {
      await Promise.allSettled([ton, annahmenAbwarten(t)]);
      if (nr !== sicherung) return false;
      flushLines();
      if (!allesGesichert(t)) await persistChain;
      return nr === sicherung && allesGesichert(t);
    };
    return (await mitFrist(alles())) === true;
  };

  /** Keine Frage ist mehr offen; wer jetzt noch auf die alte antwortet, ändert nichts. */
  const frageWeg = (): void => {
    frageZiel = undefined;
    set((s) => ({
      aufnahmenFrage: null,
      speichernFrage: null,
      frageNr: s.frageNr + 1,
    }));
  };

  /** Fragt nach nicht erkannten Aufnahmen (mit `t` nur dieses Gesprächs), falls es welche gibt. */
  const nachAufnahmenFragen = (t?: Target): void => {
    const anzahl = aufnahmenVon(t).length;
    const dieselbe = get().aufnahmenFrage !== null && frageZiel === t;
    frageZiel = t;
    set((s) => ({
      aufnahmenFrage: anzahl > 0 ? { anzahl, laeuft: false } : null,
      frageNr: dieselbe ? s.frageNr : s.frageNr + 1,
    }));
  };

  /** Fragt, was mit nicht Gespeichertem geschehen soll. */
  const nachSpeichernFragen = (aufgelegt: boolean): void =>
    set((s) => ({
      speichernFrage: { laeuft: false, aufgelegt },
      frageNr: s.frageNr + 1,
    }));

  /** Die offene Frage ist beantwortet oder überholt. */
  const frageSchliessen = (antwort: Antwort): void => {
    frageWeg();
    const weiter = nachFrage;
    nachFrage = null;
    weiter?.(antwort);
  };

  /**
   * Klärt vor dem Auflegen, was `abschluss` offen ließ: erst nicht erkannte Aufnahmen, dann nicht Gespeichertes.
   * `false` bei „Zurück“ und wenn das Ende der App übernimmt.
   */
  const klaeren = async (nr: number, t: Target): Promise<boolean> => {
    for (;;) {
      if (allesGesichert(t)) return true;
      const antwort = await new Promise<Antwort>((r) => {
        nachFrage = r;
        if (aufnahmenVon(t).length > 0) nachAufnahmenFragen(t);
        else nachSpeichernFragen(false);
      });
      if (antwort !== "geklaert") return antwort === "trotzdem";
      // Erneut Erkanntes wird gerade gespeichert.
      if (!allesGesichert(t)) await mitFrist(persistChain);
      if (nr !== sicherung) return false;
    }
  };

  /**
   * Läuft ein Anruf, dann beenden (Auflegen, Wechsel des Gesprächs, Verlassen der Seite). Was gerade gesagt oder
   * abgeschickt ist, wird vorher gespeichert, ohne Antwort (lva#1376). Bleibt etwas offen, fragt die App; mit
   * „Zurück“ läuft der Anruf weiter und das Ergebnis ist `false`. `sofort` legt ohne Frage auf und fragt danach nach
   * nicht Erkanntem. Ein Anruf, der noch startet, bricht sofort ab; gesagt ist darin noch nichts. Gesperrt bleibt es
   * in jedem Fall, bis der Anruf ganz abgebaut ist.
   */
  const endCall = async (sofort = false): Promise<boolean> => {
    const e = engine;
    if (!e || get().state === "idle") return true;
    const startet = get().state === "starting";
    const nr = ++sicherung;
    const t = target;
    set({ sichert: true });
    frageWeg();
    const gesichert = abschluss(nr, t);
    if (startet) {
      abgaenge++;
      await Promise.all([gesichert, e.stop()]);
    } else {
      await gesichert;
      if (nr === sicherung && e.erkennungOffen) await e.erkennungenAufgeben();
      if (nr === sicherung) saetzeAblegen(t);
    }
    // Hat inzwischen das Ende der App übernommen, legt es selbst auf oder lässt den Anruf laufen.
    if (nr !== sicherung) return false;
    const weiter = startet || sofort || (await klaeren(nr, t));
    if (nr !== sicherung) return false;
    if (weiter && !startet) {
      abgaenge++;
      await e.stop();
      if (nr !== sicherung) return false;
    }
    freigeben();
    if (sofort) nachAufnahmenFragen(t);
    return weiter;
  };

  /** Hebt die Sperre auf; läuft der Anruf noch, geht er weiter. */
  const freigeben = (): void => {
    sicherung++;
    set({ sichert: false });
    engine?.weiterhoeren();
    const warten = nachSperre;
    nachSperre = [];
    warten.forEach((weiter) => weiter());
  };

  /** Zustand für ein anderes (oder leeres) Gespräch zurücksetzen. */
  const switchTo = (
    next: Target,
    id: string | null,
    lines: VoiceLine[],
    usage: CallUsage,
    projectId: string | null = null,
    projektStand: string | null = null,
  ): void => {
    textRun++;
    pendingUsage = null;
    typedNext = false;
    attachmentsNext = undefined;
    herkunftNext = "selbst";
    target = next;
    engine?.setHistoryLimit(next.main ? MAIN_HISTORY_LIMIT : undefined);
    // lva#826: Jeder Gesprächswechsel schließt den Projektraum, auch wenn die Chatseite gerade nicht
    // eingehängt ist (Tastenkürzel, Hauptgespräch).
    useProjektRaum.getState().schliessen();
    set({
      conversationId: id,
      projectId,
      projektStand,
      projektHinweis: null,
      textBusy: false,
      lines,
      metrics: [],
      usage,
      error: null,
      toolStatus: null,
      notice: null,
      denken: null,
      auftrag: null,
      ready: get().state === "idle" ? null : get().ready,
    });
    // Ein Projektgespräch hat die Sprechpause des Nutzers, ein gewöhnliches die des Assistenten.
    engine?.turnNeu();
  };

  /** Das Hauptgespräch vergessen (gelöscht, archiviert, neu begonnen). */
  const clearMain = (): void => {
    saveMainConversationId(null);
    target.main = false;
    engine?.setHistoryLimit(undefined);
    set({ mainConversationId: null });
  };

  /**
   * Leeres Hauptgespräch. Ist das offene Gespräch noch leer (nichts gesagt, nichts gespeichert),
   * wird es selbst zum Hauptgespräch; sonst beginnt ein neues.
   */
  const startFreshMain = async (): Promise<void> => {
    if (target.id !== null || get().lines.length > 0)
      await get().newConversation();
    target.main = true;
    engine?.setHistoryLimit(MAIN_HISTORY_LIMIT);
  };

  /** Kern von `toggleMainCall`; läuft nie zweimal gleichzeitig. */
  const toggleMain = async (): Promise<void> => {
    const { state, mainCall } = get();
    if (state !== "idle" && mainCall) {
      await get().stopCall();
      return;
    }
    // Ein Anruf in einem anderen Gespräch endet, bevor das Hauptgespräch spricht.
    if (state !== "idle") {
      await get().stopCall();
      if (get().state !== "idle") return;
    }
    // Erst fertig speichern: ein gerade angelegtes Hauptgespräch kennt dann seine Kennung.
    await persistChain;
    const mainId = get().mainConversationId;
    if (mainId && get().conversationId !== mainId) {
      set({ error: null });
      await get().openConversation(mainId);
      if (get().conversationId !== mainId) {
        // Ohne Fehler hat ein anderer Wechsel übernommen: nichts starten.
        if (!get().error) return;
        // Gelöscht oder nicht lesbar: ein neues Hauptgespräch beginnt.
        clearMain();
        set({ error: null });
        await startFreshMain();
      }
    } else if (!mainId) {
      await startFreshMain();
    } else {
      target.main = true;
    }
    if (get().switching) return;
    // Kontext klein halten: nur die jüngsten Wechsel, nach langer Pause gar keiner.
    getEngine().setHistoryLimit(MAIN_HISTORY_LIMIT);
    getEngine().setHistory(compactMainHistory(get().lines, Date.now()));
    set({ mainCall: true });
    await get().startCall();
    if (get().state === "idle") set({ mainCall: false });
  };

  return {
    config: loadCallConfig(),
    active: false,
    state: "idle",
    ready: null,
    error: null,
    toolStatus: null,
    notice: null,
    denken: null,
    auftrag: null,
    metrics: [],
    lines: [],
    usage: EMPTY_USAGE,
    muted: false,
    textBusy: false,
    settingsOpen: false,
    settingsTab: "talk",
    conversationId: null,
    projectId: null,
    projektStand: null,
    projektHinweis: null,
    conversations: [],
    showArchived: false,
    switching: false,
    sichert: false,
    angenommen: 0,
    aufnahmenFrage: null,
    speichernFrage: null,
    frageNr: 0,
    saveError: null,
    mainConversationId: loadMainConversationId(),
    mainCall: false,
    assistentStand: { gilt: null, ausstehend: false },

    setActive: (active) => {
      if (active) visit++;
      set({ active });
    },

    setConfig: (update) => {
      const config = update(get().config);
      saveCallConfig(config);
      engine?.updateConfig(config);
      set({ config });
    },
    resetConfig: () => get().setConfig(() => DEFAULT_CALL_CONFIG),

    setMuted: (muted) => {
      engine?.setMuted(muted);
      set({ muted });
    },

    openSettings: (tab) =>
      set((s) => ({ settingsOpen: true, settingsTab: tab ?? s.settingsTab })),
    closeSettings: () => set({ settingsOpen: false }),
    setSettingsTab: (settingsTab) => set({ settingsTab }),
    knowledgeChanged: () => engine?.invalidateKnowledge(),

    startCall: async () => {
      if (get().state !== "idle" || get().switching || get().sichert) return;
      // Der Assistent steht fest, bevor das erste Wort fällt (nach dem Laden ist das kein Warten).
      const bereit = useAssistentStore.getState().bereit();
      if (bereit) await bereit;
      if (get().state !== "idle" || get().switching || get().sichert) return;
      set({ error: null });
      try {
        set({ ready: await getEngine().start() });
      } catch (e) {
        // Gestoppt, bevor der Start fertig war: kein Fehler.
        if (!(e instanceof Error && e.message === START_ABORTED))
          set({ error: String(e) });
      }
    },

    stopCall: async () => {
      if (get().sichert || !(await endCall())) return;
      set({ mainCall: false });
      flushLines();
      await persistChain;
    },

    sendText: async (text, herkunft, display, attachments, ersetzt) => {
      const clean = text.trim();
      if (!clean) return;
      const t = target;
      const abgang = abgaenge;
      set((s) => ({ angenommen: s.angenommen + 1 }));
      const bereit = useAssistentStore.getState().bereit();
      if (bereit && !get().sichert && !get().switching) {
        const fertig = vormerken(t);
        try {
          await bereit;
        } finally {
          fertig();
        }
      }
      if (
        t !== target ||
        abgang !== abgaenge ||
        get().switching ||
        get().sichert
      ) {
        // Inzwischen gewechselt, aufgelegt oder das Gespräch wird gesichert: der Beitrag gehört in sein Gespräch,
        // ohne Antwort. Beim erneuten Versuch steht er dort schon.
        if (ersetzt) return;
        beitragOhneAntwort(t, {
          text: display ?? clean,
          at: zeilenZeit(),
          mode: "typed",
          attachments,
          herkunft,
        });
        return;
      }
      const e = getEngine();
      const selbst = herkunft === "selbst" && !attachments?.length;
      set({ error: null });
      typedNext = true;
      attachmentsNext = attachments?.length ? attachments : undefined;
      herkunftNext = herkunft;
      if (e.inCall) {
        try {
          await e.sendText(clean, selbst, display, ersetzt);
        } finally {
          typedNext = false;
          attachmentsNext = undefined;
          herkunftNext = "selbst";
        }
        return;
      }
      const run = ++textRun;
      set({ textBusy: true });
      try {
        await e.sendText(clean, selbst, display, ersetzt);
      } finally {
        typedNext = false;
        attachmentsNext = undefined;
        herkunftNext = "selbst";
        // Eine abgebrochene, ältere Anfrage darf die neue nicht „fertig“ melden.
        if (run === textRun) set({ textBusy: false, denken: null });
      }
    },

    annehmen: () => {
      set((s) => ({ angenommen: s.angenommen + 1 }));
      return vormerken(null);
    },
    frageAblegen: (projectId, frage) => {
      if (!get().sichert) return false;
      beitragOhneAntwort(
        { id: null, titled: false, projectId },
        { text: frage, at: zeilenZeit(), mode: "typed", herkunft: "projekt" },
      );
      return true;
    },

    editLine: async (lineKey, text) => {
      const { lines, state, textBusy } = get();
      const line = lines.find((l) => l.id === lineKey);
      const next = text.trim().slice(0, MAX_ENTRY_CHARS);
      if (!line || !line.turnId || !lineEditable(line, state, textBusy)) return;
      if (!next || next === line.text) return;
      // Die Rückmeldung geht immer vom Original der Erkennung aus, auch nach einer zweiten Korrektur.
      const heard = line.recognized ?? line.text;
      set((s) => ({
        lines: s.lines.map((l) =>
          l.id === lineKey ? { ...l, text: next } : l,
        ),
      }));
      engine?.correctUserText(line.turnId, next);
      if (target.titelVon === lineKey) target.titelVon = undefined;
      const eintrag = entryIds.get(lineKey);
      for (const { zeile } of [...aufnahmen, ...[...saetze].map((s) => s.a)])
        if (
          zeile &&
          (zeile.id === lineKey ||
            (eintrag && entryIds.get(zeile.id) === eintrag))
        )
          zeile.geaendert = true;
      enqueueUpdate(lineKey, next, "complete");
      await persistChain;
      await sendFeedback(heard, next);
    },

    denkOffen: (seit, offen) => set((s) => denkOffenSetzen(s, seit, offen)),
    denkModell: (modell) =>
      set((s) =>
        s.denken && s.denken.modell !== modell
          ? { denken: { ...s.denken, modell } }
          : {},
      ),
    stopText: () => {
      engine?.cancelText(true);
      textRun++;
      set({ textBusy: false, denken: null });
    },

    newConversation: async () => {
      if (get().sichert) return;
      openRun++;
      set({ switching: false });
      if (!(await endCall())) return;
      flushLines();
      engine?.resetHistory();
      switchTo({ id: null, titled: false }, null, [], EMPTY_USAGE);
    },

    assistentWechseln: async (id) => {
      if (get().switching || get().sichert) return false;
      const ok = await useAssistentStore.getState().waehlen(id);
      if (!ok) return false;
      // Die Engine folgt der Auswahl (siehe Abo unten); das neue Gespräch beginnt mit Rolle und Begrüßung des neuen Assistenten.
      await get().newConversation();
      return true;
    },

    newProjectConversation: async (projectId, stand, gueltig) => {
      if (get().sichert) return null;
      const run = ++openRun;
      let angelegt: { id: string; raumGen: number } | null = null;
      set({ switching: true });
      if (!(await endCall())) {
        if (run === openRun) set({ switching: false });
        return null;
      }
      flushLines();
      await persistChain;
      try {
        // Die Bindung setzt nur das Anlegen; das Projekt prüft Rust (es muss es geben, nicht archiviert).
        const created = await invoke<ConversationRecord>(
          "conversation_create",
          {
            title: null,
            projectId,
          },
        );
        if (run !== openRun || (gueltig && !gueltig())) {
          // Überholt: das eben angelegte, leere Gespräch bleibt nicht als Waise im Projekt stehen.
          await invoke("conversation_delete", { id: created.id }).catch(
            () => undefined,
          );
          return null;
        }
        engine?.resetHistory();
        switchTo(
          { id: created.id, titled: false },
          created.id,
          [],
          EMPTY_USAGE,
          projectId,
          stand,
        );
        // Raum-Generation direkt nach dem Wechsel: wer danach einen Raum öffnet oder die Seite verlässt,
        // ändert sie, und der Aufrufer sendet dann nichts mehr.
        angelegt = { id: created.id, raumGen: useProjektRaum.getState().gen };
      } catch (e) {
        if (run === openRun) set({ error: String(e) });
      } finally {
        if (run === openRun) set({ switching: false });
      }
      // Nicht abwarten: die Liste lädt im Hintergrund, der Aufrufer prüft sofort und sendet.
      void loadConversations();
      return angelegt;
    },

    setProjektStand: (stand) =>
      set({ projektStand: stand, projektHinweis: null }),
    dismissProjektHinweis: () => set({ projektHinweis: null }),

    loadConversations,

    openConversation: async (id) => {
      if (id === get().conversationId || get().switching || get().sichert)
        return;
      const run = ++openRun;
      set({ switching: true });
      if (!(await endCall())) {
        if (run === openRun) set({ switching: false });
        return;
      }
      flushLines();
      // Das Laden ist ein Glied derselben Kette: währenddessen speichert nichts, Geladenes und Offenes passen zusammen.
      // Darin darf nichts auf `persistChain` warten.
      persistChain = persistChain.then(async () => {
        let frist: ReturnType<typeof setTimeout> | undefined;
        try {
          const detail = await Promise.race([
            invoke<ConversationDetail>("conversation_get", { id }),
            new Promise<never>((_, reject) => {
              frist = setTimeout(
                () =>
                  reject(
                    "Das Gespräch ließ sich nicht laden: keine Antwort. Bitte noch einmal öffnen.",
                  ),
                LADEFRIST_MS,
              );
            }),
          ]);
          if (run !== openRun) return;
          // Was von diesem Gespräch noch nicht gespeichert ist, gehört mit in die Ansicht, unter derselben
          // Zeilenkennung: sonst überschriebe ein später Versuch der alten Zeile eine neuere Korrektur.
          const offen = [...ausstand].filter(([, a]) => a.t.id === id);
          const lines = detail.entries
            .filter(
              (e) => (e.role === "user" || e.role === "assistant") && e.text,
            )
            .map((e) => {
              const [key, a] =
                offen.find(([k]) => entryIds.get(k) === e.id) ?? [];
              const l = lineFromEntry({ ...e, ...a?.update }, key ?? lineId++);
              entryIds.set(l.id, e.id);
              return l;
            });
          for (const [key, { entry, update }] of offen)
            if (entry)
              lines.push({
                ...lineFromEntry(
                  {
                    ...entry,
                    ...update,
                    id: `offen${key}`,
                    conversation_id: id,
                  },
                  key,
                ),
                persisted: false,
              });
          lines.sort((a, b) => a.at - b.at);
          const ziel: Target = {
            id,
            titled: detail.conversation.title !== DEFAULT_TITLE,
            main: id === get().mainConversationId,
            titelVon: offen[0]?.[1].t.titelVon,
          };
          for (const [, a] of offen) a.t = ziel;
          // Das Limit des Ziels gilt schon beim Laden (Hauptgespräch: kompakt).
          getEngine().setHistoryLimit(
            id === get().mainConversationId ? MAIN_HISTORY_LIMIT : undefined,
          );
          getEngine().setHistory(
            lines.map((l) => ({
              role: l.role,
              content: l.text,
              turnId: l.turnId,
            })),
          );
          switchTo(
            ziel,
            id,
            lines,
            usageFromEntries(detail.entries),
            // Die Bindung kommt aus dem gespeicherten Gespräch. Der Stand der Auswahl ist unbekannt, bis
            // die Person ihn sieht: ohne Stand prüft das Tor nur gegen den aktuellen Kontext.
            detail.conversation.scope?.project_id ?? null,
            null,
          );
        } catch (e) {
          if (run === openRun) set({ error: String(e) });
          void loadConversations();
        } finally {
          clearTimeout(frist);
          if (run === openRun) set({ switching: false });
        }
      });
      await persistChain;
    },

    rename: async (id, title) => {
      if (target.id === id) target.titelVon = undefined;
      try {
        await invoke("conversation_update", { id, title });
      } catch (e) {
        set({ error: String(e) });
      }
      await loadConversations();
    },

    remove: async (id) => {
      if (get().sichert) return;
      if (id === target.id) {
        // Übernimmt das Ende der App, bleibt das Gespräch mit allem, was offen ist.
        if (!(await endCall(true))) return;
        // Das Gespräch soll weg: nach nicht Erkanntem darin fragt die App nur, wenn das Löschen scheitert.
        frageWeg();
        await get().newConversation();
        if (id === target.id) return;
      }
      if (id === get().mainConversationId) clearMain();
      await persistChain;
      try {
        await invoke("conversation_delete", { id });
        // Nicht Gespeichertes eines gelöschten Gesprächs wird nicht mehr nachgeholt.
        for (const [k, a] of ausstand) if (a.t.id === id) ausstand.delete(k);
        for (const s of [...saetze]) if (s.a.t.id === id) s.ende("");
        aufnahmen = aufnahmen.filter((a) => a.t.id !== id);
        if (ausstand.size === 0) set({ saveError: null });
      } catch (e) {
        set({ error: String(e) });
        if (!get().sichert) nachAufnahmenFragen({ id, titled: false });
      }
      await loadConversations();
    },

    togglePin: async (id) => {
      const current = get().conversations.find((c) => c.id === id);
      try {
        await invoke("conversation_set_pinned", {
          id,
          pinned: !(current?.pinned ?? false),
        });
      } catch (e) {
        set({ error: String(e) });
      }
      await loadConversations();
    },

    archive: async (id, archived = true) => {
      if (get().sichert) return;
      if (archived && id === target.id) {
        await get().newConversation();
        if (id === target.id) return;
      }
      if (archived && id === get().mainConversationId) clearMain();
      await persistChain;
      try {
        await invoke("conversation_update", { id, archived });
      } catch (e) {
        set({ error: String(e) });
      }
      await loadConversations();
    },

    setShowArchived: async (showArchived) => {
      set({ showArchived });
      await loadConversations();
    },

    leave: async () => {
      const left = visit;
      // lva#826: eine laufende erste Frage im Projektraum legt nach dem Verlassen nichts mehr an.
      useProjektRaum.getState().entwerten();
      if (get().sichert) {
        await new Promise<void>((r) => nachSperre.push(r));
        if (visit !== left) return;
      }
      // Ein Anruf im Hauptgespräch läuft weiter, auch ohne die Seite (Tastenkürzel).
      if (get().mainCall && get().state !== "idle") {
        set({ active: false, settingsOpen: false });
        return;
      }
      // Die Seite ist weg: aufgelegt wird in jedem Fall, nach nicht Erkanntem fragt die App danach.
      const t = target;
      const lief = get().state !== "idle";
      if (!(await endCall(true))) {
        // Das Ende der App hat übernommen: bleibt sie offen, geht das Verlassen von vorn los.
        if (visit === left) await get().leave();
        return;
      }
      if (lief && !get().aufnahmenFrage && !allesGesichert(t))
        nachSpeichernFragen(true);
      flushLines();
      if (visit !== left) return;
      await engine?.dispose();
      if (visit !== left) return;
      set({ active: false, settingsOpen: false });
    },

    sichern: async () => {
      const nr = ++sicherung;
      // Vor dem ersten Warten: ab hier kommt nichts Neues mehr dazu.
      set({ sichert: true });
      frageSchliessen("zurueck");
      const gut = await abschluss(nr);
      if (!gut && nr === sicherung) saetzeAblegen();
      return gut;
    },

    gesichertAuflegen: () => {
      if (!get().sichert || !allesGesichert()) return false;
      if (get().state !== "idle") void engine?.stop();
      return true;
    },

    entsperren: () => {
      if (!get().sichert) {
        sicherung++;
        return;
      }
      freigeben();
      nachAufnahmenFragen();
    },

    aufnahmenErkennen: async (nr) => {
      const frage = get().aufnahmenFrage;
      if (!frage || nr !== get().frageNr || frage.laeuft) return;
      set({ aufnahmenFrage: { ...frage, laeuft: true } });
      for (const a of aufnahmenVon(frageZiel)) {
        if (!aufnahmen.includes(a)) continue;
        const text = await getEngine()
          .erkenneErneut(a)
          .catch(() => null);
        // Gescheitert oder inzwischen verworfen.
        if (text === null || !aufnahmen.includes(a)) continue;
        aufnahmeErledigt(a);
        if (text) aufnahmeUebernehmen(a, text);
      }
      // Inzwischen beantwortet oder überholt; eine neue Frage kann dieselben Aufnahmen meinen.
      if (nr !== get().frageNr) return frageNachfuehren();
      if (aufnahmenVon(frageZiel).length === 0) frageSchliessen("geklaert");
      else nachAufnahmenFragen(frageZiel);
    },
    aufnahmenVerwerfen: (nr) => {
      if (!get().aufnahmenFrage || nr !== get().frageNr) return;
      aufnahmenVon(frageZiel).forEach(aufnahmeErledigt);
      frageSchliessen("geklaert");
    },
    aufnahmenZurueck: (nr) => {
      if (get().aufnahmenFrage && nr === get().frageNr)
        frageSchliessen("zurueck");
    },
    speichernErneut: async (nr) => {
      const alt = get().speichernFrage;
      if (!alt || nr !== get().frageNr || alt.laeuft) return;
      const frage = { ...alt, laeuft: true };
      set({ speichernFrage: frage });
      const t = target;
      await mitFrist(
        annahmenAbwarten(t).then(() => {
          flushLines();
          speichern();
          return persistChain;
        }),
      );
      // Inzwischen beantwortet oder überholt.
      if (get().speichernFrage !== frage) return;
      if (allesGesichert(t)) frageSchliessen("geklaert");
      else set({ speichernFrage: alt });
    },
    speichernTrotzdem: (nr) => {
      if (get().speichernFrage && nr === get().frageNr)
        frageSchliessen("trotzdem");
    },
    speichernZurueck: (nr) => {
      if (get().speichernFrage && nr === get().frageNr)
        frageSchliessen("zurueck");
    },

    toggleMainCall: async () => {
      // Ein Druck während eines laufenden Umschaltens: läuft gerade der Start, bricht er
      // ihn ab (der Start kann lange laden); sonst wird er verworfen. Nie zwei Starts.
      if (get().sichert) return;
      if (toggling) {
        if (get().state === "starting") await endCall();
        return;
      }
      if (get().switching) return;
      toggling = true;
      try {
        await toggleMain();
      } finally {
        toggling = false;
      }
    },

    newMainConversation: async () => {
      if (get().sichert) return;
      const wasOpen = target.main;
      if (get().state !== "idle" && get().mainCall) {
        await get().stopCall();
        if (get().state !== "idle") return;
      }
      clearMain();
      // Ist das alte Hauptgespräch offen, beginnt gleich ein leeres als neues.
      if (wasOpen) await startFreshMain();
    },
  };
});

// Die Auswahl des Assistenten (und der Name für die Platzhalter) geht an die Engine, auch wenn sie erst nach dem Start
// des Gesprächs ankommt (Laden, Konto). Ob sie sofort gilt oder erst im nächsten neuen Gespräch, entscheidet die Engine
// (Rolle und Begrenzung gehören zum Beginn eines Gesprächs, `assistentStand` zeigt es an). Eine unveränderte Auswahl fasst
// die Engine nicht an.
let letzterName = useAssistentStore.getState().name;
useAssistentStore.subscribe((zustand) => {
  if (!engine) return;
  const signatur = wirkungSignatur(zustand.assistenten);
  if (signatur !== engineAssistent) {
    engineAssistent = signatur;
    engine.setAssistent(aktuelleWirkung(zustand));
  } else if (zustand.name !== letzterName) engine.werteNeu();
  letzterName = zustand.name;
});
