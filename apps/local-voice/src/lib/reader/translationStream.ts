/**
 * Hilfen für die streamende Buchübersetzung: Abschnitte, die das Backend
 * einzeln meldet (`tts-translate-chunk`), werden in Index-Reihenfolge zum
 * Gesamttext zusammengesetzt; dazu die Fortschrittsangabe.
 */

export interface TranslateChunk {
  index: number;
  total: number;
  chapter: number;
  chapters: number;
  chapterTitle: string | null;
  text: string;
  cached: boolean;
}

export interface TranslateStreamState {
  /** Fertige Abschnitte nach Index; Lücken (noch nicht da) sind undefined. */
  parts: (string | undefined)[];
  /** Anzahl der lückenlos vorhandenen Abschnitte ab Index 0. */
  contiguous: number;
}

export const emptyStream = (): TranslateStreamState => ({
  parts: [],
  contiguous: 0,
});

/** Abschnitt einfügen (unveränderlich). Doppelte Meldungen überschreiben sich. */
export function addChunk(
  state: TranslateStreamState,
  chunk: Pick<TranslateChunk, "index" | "text">,
): TranslateStreamState {
  if (!Number.isInteger(chunk.index) || chunk.index < 0) return state;
  const parts = state.parts.slice();
  parts[chunk.index] = chunk.text;
  let contiguous = state.contiguous;
  while (contiguous < parts.length && parts[contiguous] !== undefined) {
    contiguous += 1;
  }
  return { parts, contiguous };
}

/** Der bisher lückenlose Text: alle Abschnitte in Reihenfolge, mit "\n" verbunden. */
export const streamText = (state: TranslateStreamState): string =>
  state.parts.slice(0, state.contiguous).join("\n");

export interface TransformProgress {
  kind: "translation" | "summary";
  done: number;
  total: number;
  chapter?: number | null;
  chapters?: number | null;
  chapterTitle?: string | null;
  doneChars?: number | null;
  totalChars?: number | null;
  /** Fortschritt je Bereich (parallele Worker). */
  workers?: { done: number; total: number }[] | null;
}

/** Anteil je Worker 0..1 (leere Liste, wenn das Backend keine meldet). */
export const workerRatios = (p: TransformProgress): number[] =>
  (p.workers ?? []).map((w) =>
    w.total > 0 ? Math.min(1, Math.max(0, w.done / w.total)) : 0,
  );

/** Warnung (Abschnitt, dessen Marken nach dem zweiten Versuch nicht stimmen) als Zeile. */
export function warningText(w: unknown): string {
  if (typeof w === "string") return w;
  if (!w || typeof w !== "object") return String(w);
  const o = w as Record<string, unknown>;
  const where = [
    typeof o.chapter === "number" ? `Kapitel ${o.chapter + 1}` : null,
    typeof o.section === "number" ? `Abschnitt ${o.section + 1}` : null,
  ]
    .filter(Boolean)
    .join(", ");
  const msg = String(o.message ?? o.text ?? "");
  return [where, msg].filter(Boolean).join(": ");
}

/** Anteil 0..1: bevorzugt nach Zeichen, sonst nach Abschnitten. */
export function progressRatio(p: TransformProgress): number {
  const byChars =
    p.totalChars && p.totalChars > 0 && p.doneChars != null
      ? p.doneChars / p.totalChars
      : null;
  const raw = byChars ?? (p.total > 0 ? p.done / p.total : 0);
  return Math.min(1, Math.max(0, Number.isFinite(raw) ? raw : 0));
}

export const progressPercent = (p: TransformProgress): number =>
  Math.round(progressRatio(p) * 100);

/** Kapiteltitel auf eine anzeigbare Länge kürzen. */
export function shortTitle(title: string | null | undefined, max = 40): string {
  const clean = (title ?? "").replace(/\s+/g, " ").trim();
  if (clean.length <= max) return clean;
  return `${clean.slice(0, Math.max(1, max - 1)).trimEnd()}…`;
}

export interface ProgressParts {
  /** 1-basiert; null, wenn das Backend keine Kapitel meldet. */
  chapter: number | null;
  chapters: number | null;
  /** 1-basiert, auf total begrenzt. */
  section: number;
  total: number;
  percent: number;
  title: string;
}

/** Zahlen für „Kapitel 3 von 18 · Abschnitt 12 von 41 · 29 %“. `chapter` im Event ist 0-basiert. */
export function progressParts(p: TransformProgress): ProgressParts {
  const hasChapters = (p.chapters ?? 0) > 0 && p.chapter != null;
  return {
    chapter: hasChapters
      ? Math.min((p.chapter as number) + 1, p.chapters as number)
      : null,
    chapters: hasChapters ? (p.chapters as number) : null,
    section: Math.min(p.done + 1, Math.max(p.total, 1)),
    total: p.total,
    percent: progressPercent(p),
    title: shortTitle(p.chapterTitle),
  };
}

export type TranslateErrorKind =
  | "timeout"
  | "rateLimit"
  | "capacity"
  | "truncated"
  | "ownInputOnly"
  | "blocked"
  | "unknown";

export interface TranslateErrorInfo {
  kind: TranslateErrorKind;
  /** Originaltext des Modells/Backends (ohne die Ortsangabe davor). */
  detail: string;
  /** 1-basiert, wie die Backend-Meldung sie nennt; null, wenn nicht genannt. */
  chapter: number | null;
  section: number | null;
  sections: number | null;
}

/**
 * Sperre aus der Meldung des Kerns lesen; null, wenn es keine ist. Die Kennung
 * zählt nur direkt hinter den festen Vorsätzen des Kerns, die Gründe
 * nur in der letzten Klammer: Dazwischen steht der frei gewählte Name der
 * Verbindung. `own_input_only` heißt, dass die Herkunft des Seitentexts nicht
 * belegt ist (#1485).
 */
function blockedKind(text: string): "ownInputOnly" | "blocked" | null {
  const code = text
    .replace(
      /^Übersetzung bei Kapitel \d+, Abschnitt \d+ von \d+ abgebrochen: /,
      "",
    )
    .replace(
      /^(Übersetzung|Zusammenfassung|Auto-Tagging|Skript-Erzeugung) fehlgeschlagen: /,
      "",
    );
  if (/^besprechung_cloud_gesperrt(:|$)/.test(code)) return "blocked";
  if (!/^compliance_blocked(:|$)/.test(code)) return null;
  const reasons = code.match(/\(([a-z_, ]*)\)$/)?.[1].split(", ") ?? [];
  return reasons.includes("own_input_only") ? "ownInputOnly" : "blocked";
}

const ERROR_KINDS: [RegExp, TranslateErrorKind][] = [
  [/cli_timeout|timeout|timed out|zeitüberschreitung/i, "timeout"],
  [/429|rate.?limit|too many requests/i, "rateLimit"],
  [/capacity|overloaded|überlastet/i, "capacity"],
  [/truncated|abgeschnitten/i, "truncated"],
];

/**
 * Backend-Fehlermeldung in kurze Ursache und Ort zerlegen. Bekannte Fehler
 * (Zeitüberschreitung, Ratenbegrenzung, Auslastung, abgeschnittene Antwort)
 * bekommen eine Kategorie; die Oberfläche zeigt dazu einen kurzen deutschen
 * Satz und den Originaltext als Detail. Ort: „Kapitel 3, Abschnitt 2 von 5“.
 */
export function describeTranslateError(raw: string): TranslateErrorInfo {
  const text = (raw ?? "").trim();
  const num = (m: RegExpMatchArray | null, i: number) =>
    m && m[i] ? Number(m[i]) : null;
  const chapter = num(text.match(/Kapitel\s+(\d+)/i), 1);
  const sec = text.match(/Abschnitt\s+(\d+)(?:\s+von\s+(\d+))?/i);
  const afterColon = text.match(/(?:abgebrochen|unterbrochen)?:\s*([\s\S]+)$/);
  const detail = (afterColon ? afterColon[1] : text).trim();
  const kind =
    blockedKind(text) ??
    ERROR_KINDS.find(([re]) => re.test(text))?.[1] ??
    ("unknown" as const);
  return {
    kind,
    detail,
    chapter,
    section: num(sec, 1),
    sections: num(sec, 2),
  };
}

/** Textschlüssel, wenn das Regelwerk die Übersetzung gesperrt hat; sonst null. */
export function translateBlockedKey(raw: string): string | null {
  const kind = blockedKind((raw ?? "").trim());
  return kind && `tts.transform.cause.${kind}`;
}

/** Hat das Regelwerk einen KI-Auftrag gesperrt, gleich welcher Art? (#1487) */
export function isBlockedError(raw: string): boolean {
  return blockedKind((raw ?? "").trim()) !== null;
}

/** Mittlere Zeichenzahl je Abschnitt, auf 100 gerundet; null ohne Angaben. */
export function sectionChars(p: TransformProgress): number | null {
  if (!p.totalChars || p.totalChars <= 0 || p.total <= 0) return null;
  return Math.max(100, Math.round(p.totalChars / p.total / 100) * 100);
}

export type WorkerStatus = "done" | "running" | "waiting";

/** Zustand eines Workers; ohne Farbe am Text erkennbar („fertig ✓“, „läuft“, „wartet“). */
export function workerStatus(
  w: { done: number; total: number },
  p: Pick<TransformProgress, "done">,
): WorkerStatus {
  if (w.total <= 0) return "waiting";
  if (w.done >= w.total) return "done";
  return w.done === 0 && p.done === 0 ? "waiting" : "running";
}
