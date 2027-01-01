import { invoke } from "@tauri-apps/api/core";
import {
  commands,
  type AppSettings,
  type Assessment,
  type LlmModelConfig,
  type ModelCompliance,
} from "@/bindings";
import { modelLabel } from "@/lib/modelNames";
import { ANNOUNCE } from "./ueberbrueckung";
import { sofortModell } from "./sofort";
import { KNOWLEDGE_AREAS, NOTEBOOK_AREA, type KnowledgeArea } from "./bereiche";
import { kleinstesBudget, mitRolle, rollenBudget } from "./profil/wirkung";
import type { Rollenblock } from "./assistenten";
import type { ChatMessage, ChatSide } from "@/vendor/wai-voice/backend.ts";
import type {
  ModelMessage,
  Souveraenitaet,
  VoiceModel,
} from "@/vendor/wai-voice/model.ts";
import { createOrchestrator } from "@/vendor/wai-voice/orchestrator.ts";
import { blockedBy } from "./souveraenitaet";
import {
  createToolRegistry,
  type VoiceTool,
  type VoiceToolResult,
} from "@/vendor/wai-voice/tools.ts";

// Der Orchestrator aus @wai/voice (vendort) im Sprachgespräch, Stufe 2:
// Sprecher = das aktive Sprachmodell, Denker = ein zweites Modell (optional),
// Werkzeuge = die lesenden Werkzeuge der Agentenbrücke (`voice_tools_list`,
// `voice_tool_call`). Ohne Denker und ohne Werkzeuge baut die Engine keinen
// Orchestrator; der alte Weg (`voice_call_chat`) bleibt unverändert.

export type { Souveraenitaet };
export { blockedBy } from "./souveraenitaet";

/** Stufen der Souveränität, die das Gespräch anbietet (ohne Rückfall auf „frei“). */
export const SOUVERAENITAET_STUFEN: readonly Souveraenitaet[] = [
  "nur_lokal",
  "eu",
  "frei",
];

export const DEFAULT_SOUVERAENITAET: Souveraenitaet = "nur_lokal";

/** Wissensbereich der Sitzung: Local Voice AI kennt nur einen (die eigenen Daten). */
export const SESSION_BEREICH = "lva";

/** Einstellungen des Orchestrators (Teil von `CallConfig`). */
export interface OrchestrationConfig {
  /** Kennung des Denker-Modells (`llm_models[].id`); leer = kein Denker. */
  denkerModelId: string;
  souveraenitaet: Souveraenitaet;
  /** Lesende LVA-Werkzeuge nutzen. */
  useTools: boolean;
  /** Sofort-Sprecher im Sprachgespräch: ein lokales Modell antwortet zuerst (Standard: an). */
  sofort?: boolean;
  /** Lokales Modell des Sofort-Sprechers (`llm_models[].id`); fehlt = das erste lokale Modell. */
  sofortModellId?: string;
}

export const DEFAULT_ORCHESTRATION: OrchestrationConfig = {
  denkerModelId: "",
  souveraenitaet: DEFAULT_SOUVERAENITAET,
  useTools: true,
};

/** Was die Oberfläche zeigt, wenn der Orchestrator etwas tut oder nicht darf. */
export type CallStatus =
  | { kind: "tool"; tool: string }
  | { kind: "notice"; code: "speaker_blocked" | "denker_blocked" };

/** Werkzeug, wie `voice_tools_list` es liefert (Rust: `VoiceToolInfo`). */
export interface VoiceToolInfo {
  name: string;
  title: string;
  description: string;
  parameters_json: string;
  capability: string;
}

/** Ein Modell der Auswahl samt Herkunft (für die Souveränitätsprüfung). */
export interface ModelDescription {
  id: string;
  label: string;
  local: boolean;
  jurisdiction?: "eu" | "other";
  /** Kontext des Modells in Token, wenn die Einstellungen ihn nennen (für das Budget des Rollenblocks). */
  contextTokens?: number;
}

/**
 * Was der gewählte Assistent (lva#556) am Schritt ändert; fehlt bei „Alles“ und ohne Auswahl. Der Rollenblock hängt vom
 * Budget ab, das die Sitzung aus den beteiligten Modellen bestimmt; die Begrenzung schneidet die Bereiche (Schlüssel des PC),
 * `null` heißt nicht begrenzt.
 */
export interface AssistentSicht {
  rolle(budgetZeichen: number): Rollenblock;
  grenze: readonly string[] | null;
}

/** Verbrauch eines Durchgangs, wie `voice_call_turn` ihn meldet. */
export interface TurnUsage {
  prompt_tokens: number;
  completion_tokens: number;
  usage_event_id?: number | null;
  usage_event_ids?: number[];
  provider_id?: string | null;
  local?: boolean;
}

export interface TurnEvent {
  kind: string;
  text?: string;
  usage?: TurnUsage;
  ohne_quelle?: boolean;
}

export interface OrchestrationDeps {
  /** Typisierte Ablehnung; auch wenn der Orchestrator danach noch einen Rückfall versucht. */
  onFehler?(
    fehler: unknown,
    requestId: string,
    /** Kennung, unter der die Anfrage an den Kern ging (je Durchgang eine eigene). */
    anfrage?: string,
  ): void;
  /** Hört auf die Ereignisse einer Anfrage (`voice-call`); gibt die Abmeldung zurück. */
  subscribe(
    requestId: string,
    handler: (e: TurnEvent) => void,
  ): Promise<() => void>;
  onUsage(usage: TurnUsage): void;
  onStatus(status: CallStatus | null): void;
  /** Das laufende Gespräch (es bleibt den Gesprächswerkzeugen verborgen); `null` bis zum ersten Beitrag; wartet auf ein laufendes Speichern. */
  conversationId?(): string | null | Promise<string | null>;
  /** Schlüssel der letzten Ausgabe in Rust (Tor: „ja“ nach einer Rückfrage, „wiederholen“); sonst `conversationId`. */
  ausgabeKey?(): string | null | Promise<string | null>;
  /** Der selbst eingegebene Text zur Anfrage `requestId`; `null` mit Anhang. */
  eingabe?(requestId: string): string | null;
  /** Denktext (Reasoning) eines Modells zur Anfrage `requestId`; nur für die Denk-Anzeige. */
  onDenktext?(requestId: string, text: string): void;
  /** Belegstatus der tatsächlichen Antwort, nicht des Sofort-Sprechers. */
  onBelegstatus?(requestId: string, ohneQuelle: boolean): void;
}

export interface Prepared {
  /** `null`: nichts zu orchestrieren, der alte Weg gilt (außer bei `blocked`). */
  side: ChatSide | null;
  /** Der Sprecher ist bei der Souveränität gesperrt: es gibt kein Gespräch mit diesem Modell. */
  blocked: boolean;
  /** Systemanweisung samt Hinweis auf nicht freigegebene Wissensbereiche (gilt auch für den alten Weg). */
  systemPrompt: string;
  /**
   * Sofort-Sprecher (`sofort.ts`): ein lokales Modell, das zuerst antwortet, wenn das Modell des
   * Gesprächs nicht lokal ist. Läuft immer mit „nur lokal“; `null` ohne lokales Modell.
   */
  sofort?: VoiceModel | null;
  /**
   * Rollenblock des gewählten Assistenten für den Sofort-Sprecher (sein Budget richtet sich nach seinem eigenen Kontext);
   * leer ohne Assistent oder ohne Anweisungen.
   */
  sofortRolle?: string;
}

/** Ländercodes der EU (ISO 3166-1 alpha-2): dort sitzende Anbieter gelten als „EU“. */
const EU_COUNTRIES = new Set([
  "AT",
  "BE",
  "BG",
  "HR",
  "CY",
  "CZ",
  "DK",
  "EE",
  "FI",
  "FR",
  "DE",
  "GR",
  "HU",
  "IE",
  "IT",
  "LV",
  "LT",
  "LU",
  "MT",
  "NL",
  "PL",
  "PT",
  "RO",
  "SK",
  "SI",
  "ES",
  "SE",
  "EU",
]);

/** Ein Cloud-Modell zählt als EU, wenn alle bekannten Verarbeitungsländer in der EU liegen. */
export function jurisdictionOf(a: Assessment): "eu" | "other" {
  return a.countries.length > 0 &&
    a.countries.every((c) => EU_COUNTRIES.has(c.toUpperCase()))
    ? "eu"
    : "other";
}

/** Kontext eines Modells in Token: das Kleinere aus Eingabegrenze und Kontextgrenze, wenn sie gesetzt sind. */
export function kontextGroesse(
  m: Pick<LlmModelConfig, "max_input_tokens" | "context_limit">,
): number | undefined {
  const werte = [m.max_input_tokens, m.context_limit].filter(
    (n): n is number => typeof n === "number" && Number.isFinite(n) && n > 0,
  );
  return werte.length > 0 ? Math.min(...werte) : undefined;
}

/** Die freigegebenen Modelle der Einstellungen mit Herkunft. */
export function describeModels(
  settings: Pick<AppSettings, "llm_models" | "llm_connections">,
  assessed: Record<string, Assessment>,
): ModelDescription[] {
  const connections = new Map(
    (settings.llm_connections ?? []).map((c) => [c.id, c]),
  );
  return (settings.llm_models ?? []).flatMap((m): ModelDescription[] => {
    const connection = connections.get(m.connection_id);
    if (!connection || m.enabled === false || connection.enabled === false)
      return [];
    const assessment = assessed[m.id];
    const local = assessment ? !assessment.cloud : connection.kind === "local";
    const contextTokens = kontextGroesse(m);
    return [
      {
        id: m.id,
        label: modelLabel(m.remote_id, m.label),
        local,
        ...(contextTokens ? { contextTokens } : {}),
        ...(local || !assessment
          ? {}
          : { jurisdiction: jurisdictionOf(assessment) }),
      },
    ];
  });
}

export function assessedById(
  list: ModelCompliance[] | null | undefined,
): Record<string, Assessment> {
  const out: Record<string, Assessment> = {};
  for (const m of list ?? []) out[m.model_id] = m.assessment;
  return out;
}

export {
  ALL_AREAS,
  GLOBAL_AREAS,
  KNOWLEDGE_AREAS,
  NOTEBOOK_AREA,
} from "./bereiche";
export type { GlobalArea, KnowledgeArea, NotebookArea } from "./bereiche";

/** Deutsche Namen der Bereiche für den Hinweis an das Modell (Transkripte hängen an den Besprechungen). */
const AREA_LABEL: Record<KnowledgeArea | "transcripts", string> = {
  meetings: "Besprechungen",
  transcripts: "Transkripte",
  dictations: "Diktate",
  conversations: "frühere Gespräche",
  calendar: "Termine",
  tts: "Vorlesen-Seiten",
};

/** Die freigegebenen Bereiche samt Unterschalter, wie die Einstellungen sie halten. */
export interface KnowledgeState {
  areas: KnowledgeArea[];
  /** `voice_call_read_transcripts`: wirkt nur mit „Besprechungen“. */
  transcripts: boolean;
  /** Bereich „Notizbuch“ an (Abschnitte wählt die eigene Einstellung). */
  notebook?: boolean;
}

export const NO_KNOWLEDGE: KnowledgeState = { areas: [], transcripts: false };

export function knowledgeFrom(
  settings: Pick<
    AppSettings,
    "voice_call_knowledge" | "voice_call_read_transcripts"
  > | null,
): KnowledgeState {
  const raw = settings?.voice_call_knowledge ?? [];
  return {
    areas: KNOWLEDGE_AREAS.filter((a) => raw.includes(a)),
    transcripts: settings?.voice_call_read_transcripts ?? false,
    notebook: raw.includes(NOTEBOOK_AREA),
  };
}

/** Kein Bereich frei (der Standard): das Gespräch bekommt keine Wissenswerkzeuge. */
export function noKnowledge(k: KnowledgeState): boolean {
  return k.areas.length === 0 && !k.notebook;
}

const HINT_ORDER = [
  "meetings",
  "transcripts",
  "dictations",
  "conversations",
  "calendar",
  "tts",
] as const;

/** Namen der Bereiche, die das Modell nicht sieht (Transkripte nur, wenn die Besprechungen frei sind). */
export function missingAreas(k: KnowledgeState): string[] {
  return HINT_ORDER.filter((a) =>
    a === "transcripts"
      ? k.areas.includes("meetings") && !k.transcripts
      : !k.areas.includes(a),
  ).map((a) => AREA_LABEL[a]);
}

/**
 * Namen der Bereiche, die der gewählte Assistent ausschließt (Transkripte hängen an den Besprechungen). Ohne Begrenzung
 * (`null`, „Alles“) keiner.
 */
export function excludedAreas(grenze: readonly string[] | null): string[] {
  if (grenze === null) return [];
  return HINT_ORDER.filter((a) =>
    a === "transcripts" ? !grenze.includes("meetings") : !grenze.includes(a),
  ).map((a) => AREA_LABEL[a]);
}

function aufzaehlung(namen: readonly string[]): string {
  return namen.length === 1
    ? namen[0]
    : `${namen.slice(0, -1).join(", ")} und ${namen[namen.length - 1]}`;
}

/**
 * Kurzer Hinweis an das Modell, welche Bereiche es nicht sieht. Leer, wenn alles frei ist. Das Modell
 * soll nie behaupten, die App habe solche Daten nicht, sondern auf die Freigabe verweisen. Mit `grenze` (gewählter
 * Assistent, lva#556) kommt ein zweiter Satz für die Bereiche, die der Assistent ausschließt; sie stehen nicht im Satz
 * über die Freigabe (der Nutzer kann sie dort nicht ändern). Ohne `grenze` bleibt der Text, wie er war.
 */
export function knowledgeHint(
  k: KnowledgeState,
  grenze: readonly string[] | null = null,
): string {
  const ausgeschlossen = excludedAreas(grenze);
  const fehlt = missingAreas(k).filter((n) => !ausgeschlossen.includes(n));
  if (fehlt.length === 0 && ausgeschlossen.length === 0) return "";
  const teile = [
    "Die App kennt Besprechungen, Diktate, frühere Gespräche, Termine und Vorlesen-Seiten des Nutzers.",
  ];
  if (fehlt.length > 0)
    teile.push(
      `Dir sind davon nicht freigegeben: ${aufzaehlung(fehlt)}. Behaupte nie, die App habe solche Daten nicht oder du hättest keinen Zugriff auf sie. Sage stattdessen kurz, dass der Nutzer sie unter „Gesprächseinstellungen → Wissen“ freigeben kann.`,
    );
  if (ausgeschlossen.length > 0)
    teile.push(
      `Dieser Assistent nutzt davon nicht: ${aufzaehlung(ausgeschlossen)}. Behaupte nie, die App habe solche Daten nicht. Sage stattdessen kurz, dass dieser Assistent sie nicht einbezieht und der Nutzer dafür einen anderen Assistenten wählen kann.`,
    );
  return teile.join(" ");
}

/** Systemanweisung samt Hinweis auf fehlende Bereiche (und, mit `grenze`, auf die Bereiche, die der Assistent ausschließt). */
export function withKnowledgeHint(
  prompt: string,
  k: KnowledgeState,
  grenze: readonly string[] | null = null,
): string {
  const hint = knowledgeHint(k, grenze);
  return hint ? `${prompt}\n\n${hint}` : prompt;
}

/** Wie lange nach dem Rückgabewert noch auf den Verbrauch gewartet wird (ms). */
const USAGE_WAIT_MS = 1500;
/** Wächter: ein Modell-Durchgang darf höchstens so lange laufen (ms), ein Werkzeug so lange. */
export const TURN_TIMEOUT_MS = 20_000;
export const TOOL_TIMEOUT_MS = 10_000;
/** Gesprochen, wenn der Wächter anschlägt. */
export const TURN_TIMEOUT_TEXT = "Das Modell antwortet gerade nicht.";
export const TOOL_TIMEOUT_TEXT =
  "Das Werkzeug hat nicht rechtzeitig geantwortet.";

/** `eingabe`: der selbst eingegebene Text dieses Schritts; Rust prüft, ob er allein gehen darf (lva#1414). */
function wireMessages(
  messages: ModelMessage[],
  eingabe: string | null = null,
): { role: string; content: string; selbst?: boolean }[] {
  const eigene = messages
    .map((m) => m.role === "user" && m.content === eingabe)
    .lastIndexOf(true);
  return messages.map((m, i) => ({
    role: m.role === "tool" ? "user" : m.role,
    content: m.content,
    ...(i === eigene ? { selbst: true } : {}),
  }));
}

let turnCounter = 0;

/** Funktion des Sprechers in `function_models` (wie `FN_VOICE_SPEAKER` in Rust). */
export const VOICE_SPEAKER = "voice_speaker";

type SpeakerSettings = Pick<
  AppSettings,
  "function_models" | "llm_active_model_id" | "llm_models" | "llm_connections"
>;

/**
 * Kennung des Sprechers wie in Rust (`for_function`): das Modell der Funktion
 * „Sprachgespräch“, wenn es freigegeben und seine Verbindung an ist, sonst das
 * Standardmodell. Gilt für Orchestrator, Infozeile und Gesprächseinstellungen.
 */
export function speakerModelId(s: Partial<SpeakerSettings>): string | null {
  const chosen = s.function_models?.[VOICE_SPEAKER]?.model_id;
  const on = new Set(
    (s.llm_connections ?? [])
      .filter((c) => c.enabled !== false)
      .map((c) => c.id),
  );
  const selectable =
    !!chosen &&
    (s.llm_models ?? []).some(
      (m) => m.id === chosen && m.enabled !== false && on.has(m.connection_id),
    );
  return selectable ? chosen : (s.llm_active_model_id ?? null);
}

/**
 * Ein Modell als `VoiceModel`: jeder Durchgang ist ein `voice_call_turn` mit eigener Kennung
 * (so bricht der Abbruch genau ihn ab) und ausdrücklicher Modellkennung samt Souveränitätsstufe
 * (Rust lehnt ein unzulässiges Modell selbst ab). Ein Wächter bricht einen hängenden Durchgang
 * nach `TURN_TIMEOUT_MS` ab; die Meldung wird gesprochen.
 */
function makeModel(
  info: ModelDescription,
  stufe: Souveraenitaet,
  deps: OrchestrationDeps,
  forFunction: string | null = null,
  /** Sofort-Sprecher: Rust merkt keine Ausgabe, zeigt keinen Denktext und lehnt Projekt-/Notizbuchgespräche ab. */
  ohneGespraech = false,
): VoiceModel {
  return {
    id: info.id,
    label: info.label,
    local: info.local,
    jurisdiction: info.jurisdiction,
    supportsTools: false,
    async turn(req) {
      const turnId = `${req.requestId}~${turnCounter++}`;
      let usageSeen!: () => void;
      const usageP = new Promise<void>((r) => (usageSeen = r));
      let onText = req.onText;
      const off = await deps.subscribe(turnId, (e) => {
        if (
          e.kind === "delta" && e.text &&
          e.ohne_quelle !== undefined && !ohneGespraech
        )
          deps.onBelegstatus?.(req.requestId, e.ohne_quelle);
        if (e.kind === "delta" && e.text) onText(e.text);
        // Denktext nur für die Anzeige; der Sofort-Sprecher zeigt keinen.
        if (e.kind === "reasoning" && e.text && !ohneGespraech)
          deps.onDenktext?.(req.requestId, e.text);
        if ((e.kind === "usage" || e.kind === "done") && e.usage)
          deps.onUsage(e.usage);
        if (e.kind === "usage" || e.kind === "done" || e.kind === "failed")
          usageSeen();
      });
      const cancel = () => {
        clearTimeout(timer);
        void invoke("voice_call_cancel", { requestId: turnId }).catch(
          () => undefined,
        );
      };
      let timedOut = false;
      const timer = setTimeout(() => {
        if (req.signal.aborted) return;
        timedOut = true;
        void invoke("voice_call_frist", { requestId: turnId }).catch(() => undefined);
        if (!ohneGespraech) deps.onFehler?.("voiceCall.fehler.zeitueberschreitung", req.requestId);
      }, TURN_TIMEOUT_MS);
      if (req.signal.aborted) cancel();
      req.signal.addEventListener("abort", cancel, { once: true });
      try {
        const text = await invoke<string>("voice_call_turn", {
          requestId: turnId,
          messages: wireMessages(
            req.messages,
            deps.eingabe?.(req.requestId) ?? null,
          ),
          modelId: info.id,
          stufe,
          forFunction,
          // Auch der Sofort-Sprecher nennt das Gespräch: Rust lehnt ihn in Projekt- und
          // Notizbuchgesprächen ab und merkt seine Ausgabe nicht (`nurSprecher`).
          conversationId:
            (await (deps.ausgabeKey ?? deps.conversationId)?.()) ?? null,
          nurSprecher: ohneGespraech,
        });
        clearTimeout(timer);
        // Auch nach Abbruch noch kurz auf den Verbrauch warten: er zählt trotzdem.
        await Promise.race([
          usageP,
          new Promise<void>((r) => setTimeout(r, USAGE_WAIT_MS)),
        ]);
        if (timedOut && !req.signal.aborted) {
          req.onText(TURN_TIMEOUT_TEXT);
          return { text: TURN_TIMEOUT_TEXT, toolCalls: [] };
        }
        onText = () => undefined;
        return { text, toolCalls: [] };
      } catch (e) {
        if (!req.signal.aborted && !ohneGespraech) deps.onFehler?.(e, req.requestId, turnId);
        throw e;
      } finally {
        clearTimeout(timer);
        req.signal.removeEventListener("abort", cancel);
        off();
      }
    },
  };
}

function parseParameters(json: string): VoiceTool["parameters"] | null {
  try {
    const parsed: unknown = JSON.parse(json);
    if (typeof parsed !== "object" || parsed === null) return null;
    return parsed as VoiceTool["parameters"];
  } catch {
    return null;
  }
}

/**
 * Werkzeuge mit persönlichen Daten (Notizbuch): ihre Ergebnisse dürfen nur an ein lokales Modell
 * gehen (Codex lva#414 M1). Rust setzt das vor jedem Modellaufruf durch; die Oberfläche bietet sie
 * einem Cloud-Sprecher deshalb gar nicht erst an.
 */
export function isLocalOnlyTool(name: string): boolean {
  return name.startsWith("notizbuch_");
}

export function onlyLocalAllowed(
  tools: VoiceTool[],
  speaker: Pick<ModelDescription, "local">,
): VoiceTool[] {
  return speaker.local ? tools : tools.filter((t) => !isLocalOnlyTool(t.name));
}

/** Werkzeuge der Brücke als Registrierung; was der Vertrag nicht annimmt, fehlt. */
export function toolsFrom(infos: VoiceToolInfo[]): VoiceTool[] {
  const registry = createToolRegistry();
  const accepted: VoiceTool[] = [];
  for (const info of infos) {
    const parameters = parseParameters(info.parameters_json);
    if (!parameters) continue;
    const tool: VoiceTool = {
      vertrag: 1,
      name: info.name,
      description: info.description,
      parameters,
      level: "lesen",
      bereich: SESSION_BEREICH,
      ankuendigung: ANNOUNCE[info.name],
    };
    try {
      registry.register(tool);
      accepted.push(tool);
    } catch {
      // Ein Werkzeug außerhalb der erlaubten Schema-Teilmenge wird nicht angeboten.
    }
  }
  return accepted;
}

async function listTools(
  grenze: readonly string[] | null,
): Promise<VoiceTool[]> {
  try {
    const list = await invoke<VoiceToolInfo[] | null>("voice_tools_list", {
      grenze,
    });
    return toolsFrom(Array.isArray(list) ? list : []);
  } catch {
    return [];
  }
}

interface LoadedModels {
  active: ModelDescription | null;
  all: ModelDescription[];
  /** Lokales Modell für den Sofort-Sprecher; nur, wenn das Modell des Gesprächs nicht lokal ist. */
  /** Freigegebene Wissensbereiche (Einstellungen), gelesen mit den Modellen. */
  knowledge: KnowledgeState;
}

async function loadModels(): Promise<LoadedModels> {
  const [settings, compliance] = await Promise.all([
    commands.getAppSettings().catch(() => null),
    commands.complianceAssessModels().catch(() => null),
  ]);
  if (!settings || settings.status !== "ok")
    return { active: null, all: [], knowledge: NO_KNOWLEDGE };
  const all = describeModels(settings.data, assessedById(compliance));
  const speakerId = speakerModelId(settings.data);
  const active = all.find((m) => m.id === speakerId) ?? null;
  return {
    active,
    all,
    knowledge: knowledgeFrom(settings.data),
  };
}

/** Fehlertext eines Werkzeugs für das Modell: kurz, ohne Steuerzeichen. */
function errorText(e: unknown): string {
  const raw = e instanceof Error ? e.message : String(e);
  return raw.replace(/[\u0000-\u001f]/g, " ").slice(0, 500);
}

/**
 * Ruft ein Werkzeug der Brücke. Ein Fehler oder Zeitablauf kommt als Text-Ergebnis zurück
 * (das Modell spricht ihn aus), nie als Ausnahme.
 */
async function runTool(
  tool: VoiceTool,
  args: Record<string, unknown>,
  conversationId: string | null,
  grenze: readonly string[] | null,
): Promise<VoiceToolResult> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<VoiceToolResult>((resolve) => {
    timer = setTimeout(
      () => resolve({ text: TOOL_TIMEOUT_TEXT, bereich: tool.bereich }),
      TOOL_TIMEOUT_MS,
    );
  });
  const call = invoke<string>("voice_tool_call", {
    name: tool.name,
    args: JSON.stringify(args),
    conversationId,
    grenze,
  }).then(
    (text): VoiceToolResult => ({ text, bereich: tool.bereich }),
    (e: unknown): VoiceToolResult => ({
      text: errorText(e),
      bereich: tool.bereich,
    }),
  );
  try {
    return await Promise.race([call, timeout]);
  } finally {
    clearTimeout(timer);
  }
}

/**
 * Der Orchestrator eines Gesprächs (eine je Engine). Hält Werkzeugliste, Modelle und den
 * gebauten Orchestrator zwischen den Schritten (je Gespräch statt je Satz); `invalidate`
 * verwirft alles (Einstellungen oder Gespräch gewechselt), `dispose` bricht Laufendes ab.
 */
export class OrchestrationSession {
  private tools: VoiceTool[] | null = null;
  /** Begrenzung (JSON), unter der `tools` geladen wurde: eine andere Begrenzung lädt neu. */
  private toolsGrenze = "";
  private models: LoadedModels | null = null;
  private side: ChatSide | null = null;
  private sideKey = "";
  private sofort: VoiceModel | null = null;

  constructor(private readonly deps: OrchestrationDeps) {}

  /** Orchestrator beenden, Zwischenspeicher behalten (Stopp). */
  dispose(): void {
    this.side?.dispose?.();
    this.side = null;
    this.sideKey = "";
  }

  /** Alles verwerfen: nächster Schritt liest Einstellungen, Modelle und Werkzeuge neu. */
  invalidate(): void {
    this.dispose();
    this.tools = null;
    this.toolsGrenze = "";
    this.models = null;
    this.sofort = null;
  }

  /**
   * Bereitet den nächsten Schritt vor. Die Prüfung des Sprechers gilt immer, auch ohne Denker und
   * Werkzeuge: ist er bei der Souveränität gesperrt, gibt es kein Gespräch mit ihm (`blocked`).
   */
  async prepare(
    cfg: OrchestrationConfig & {
      systemPrompt: string;
      /** Der gewählte Assistent (lva#556); fehlt bei „Alles“. */
      assistent?: AssistentSicht | null;
    },
  ): Promise<Prepared> {
    const deps = this.deps;
    this.models ??= await loadModels();
    const { active, all, knowledge } = this.models;
    const assistent = cfg.assistent ?? null;
    const grenze = assistent?.grenze ?? null;
    const grenzeKey = JSON.stringify(grenze);
    const denkerInfo =
      cfg.denkerModelId !== ""
        ? all.find((m) => m.id === cfg.denkerModelId)
        : undefined;
    const denker =
      denkerInfo && !blockedBy(denkerInfo, cfg.souveraenitaet)
        ? denkerInfo
        : undefined;
    // Sprecher und Denker bekommen denselben Block: das kleinere Budget gilt. Der Rollenblock steht VOR den Regeln.
    const rolle = assistent
      ? assistent.rolle(
          kleinstesBudget(
            [active, denker].filter((m): m is ModelDescription => !!m),
          ),
        ).text
      : "";
    const systemPrompt = mitRolle(
      rolle,
      withKnowledgeHint(cfg.systemPrompt, knowledge, grenze),
    );
    if (!active) return { side: null, blocked: false, systemPrompt };
    if (blockedBy(active, cfg.souveraenitaet)) {
      deps.onStatus({ kind: "notice", code: "speaker_blocked" });
      return { side: null, blocked: true, systemPrompt };
    }
    const sofortInfo =
      cfg.sofort === false
        ? null
        : sofortModell(active, all, cfg.sofortModellId ?? null);
    this.sofort =
      sofortInfo && this.sofort?.id === sofortInfo.id
        ? this.sofort
        : sofortInfo
          ? makeModel(sofortInfo, "nur_lokal", deps, null, true)
          : null;
    const sofort = this.sofort;
    const sofortRolle =
      assistent && sofortInfo
        ? assistent.rolle(rollenBudget(sofortInfo)).text
        : "";
    if (cfg.useTools && (!this.tools || this.toolsGrenze !== grenzeKey)) {
      this.tools = await listTools(grenze);
      this.toolsGrenze = grenzeKey;
    }
    const offered = onlyLocalAllowed(
      cfg.useTools ? (this.tools ?? []) : [],
      active,
    );
    if (denkerInfo && blockedBy(denkerInfo, cfg.souveraenitaet)) {
      deps.onStatus({ kind: "notice", code: "denker_blocked" });
    }
    if (offered.length === 0 && !denker)
      return { side: null, blocked: false, systemPrompt, sofort, sofortRolle };

    const key = JSON.stringify([
      cfg,
      systemPrompt,
      active.id,
      denker?.id ?? null,
      offered.map((t) => t.name),
    ]);
    if (this.side && key === this.sideKey)
      return {
        side: this.side,
        blocked: false,
        systemPrompt,
        sofort,
        sofortRolle,
      };
    this.dispose();
    const names = new Set(offered.map((t) => t.name));
    const stufe = cfg.souveraenitaet;
    this.side = createOrchestrator({
      sprecher: makeModel(active, stufe, deps, VOICE_SPEAKER),
      denker: denker ? makeModel(denker, stufe, deps) : undefined,
      tools: offered,
      bereich: SESSION_BEREICH,
      souveraenitaet: stufe,
      systemPrompt,
      authorize: async (tool, _args, bereich) =>
        bereich === SESSION_BEREICH &&
        tool.bereich === bereich &&
        names.has(tool.name) &&
        !blockedBy(active, stufe),
      run: async (tool, args, signal) => {
        if (!signal?.aborted) deps.onStatus({ kind: "tool", tool: tool.name });
        try {
          const id = (await deps.conversationId?.()) ?? null;
          return await runTool(tool, args, id, grenze);
        } finally {
          deps.onStatus(null);
        }
      },
    });
    this.sideKey = key;
    return {
      side: this.side,
      blocked: false,
      systemPrompt,
      sofort,
      sofortRolle,
    };
  }
}

export type { ChatMessage };
