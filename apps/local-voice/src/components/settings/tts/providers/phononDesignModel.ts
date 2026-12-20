/**
 * Reine Logik des Phonon-Stimmen-Designers (lva#1235): Merkmale einer Stimme,
 * daraus die Beschreibung für Gradium Voice Design, Speichern der Merkmale im
 * Entwurf (JSON) und die Vorlagen (zuerst der Weihnachtsmann).
 *
 * Die Beschreibung ist bewusst deutsch und kurz (fünf Sätze: Wer, Rolle,
 * Akzent, Stimmung, Klang; dann der Freitext) und nie länger als
 * {@link PROMPT_MAX} Zeichen, wie Gradium es verlangt.
 */

/** Längste Beschreibung, die Gradium Voice Design annimmt. */
export const PROMPT_MAX = 500;
/** Längster Probetext einer Hörprobe bei Gradium. */
export const PROBE_MAX = 300;
/** Längste Rolle und längster Freitext in den Merkmalen. */
export const ROLE_MAX = 120;
export const FREE_TEXT_MAX = 300;
/** Längster Name eines Entwurfs, einer Version und einer Stimme (wie im Backend). */
export const DRAFT_NAME_MAX = 40;
/** Kandidaten je Erzeugen (Gradium: 1 bis 5). */
export const SAMPLES_MIN = 1;
export const SAMPLES_MAX = 5;
export const SAMPLES_DEFAULT = 3;
/** Regler „Charakter“ (1 = unverändert). */
export const CHARACTER_MIN = 0.5;
export const CHARACTER_MAX = 1.6;
/** Sprachen, die Gradium Voice Design annimmt; Deutsch zuerst. */
export const DESIGN_LANGUAGES = [
  "de",
  "en",
  "fr",
  "es",
  "pt",
  "it",
  "nl",
  "pl",
  "sv",
  "no",
  "fi",
  "ar",
  "hi",
  "ja",
  "ko",
] as const;

export const GENDERS = ["male", "female", "neutral"] as const;
export const AGES = ["child", "young", "middle", "older", "old"] as const;
export const PITCHES = [
  "veryLow",
  "low",
  "medium",
  "high",
  "veryHigh",
] as const;
export const TIMBRES = [
  "clear",
  "warm",
  "rough",
  "hoarse",
  "smoker",
  "breathy",
  "nasal",
] as const;
export const PACES = ["slow", "calm", "normal", "lively", "fast"] as const;
export const MOODS = [
  "friendly",
  "cheerful",
  "serious",
  "mysterious",
  "fatherly",
  "strict",
  "excited",
] as const;
export const ACCENTS = [
  "standard",
  "southern",
  "northern",
  "austrian",
  "swiss",
  "english",
  "none",
] as const;

export type Gender = (typeof GENDERS)[number];
export type Age = (typeof AGES)[number];
export type Pitch = (typeof PITCHES)[number];
export type Timbre = (typeof TIMBRES)[number];
export type Pace = (typeof PACES)[number];
export type Mood = (typeof MOODS)[number];
export type Accent = (typeof ACCENTS)[number];

/** Merkmale einer Stimme, wie die Oberfläche sie zeigt. `null` = keine Angabe. */
export interface VoiceTraits {
  gender: Gender | null;
  age: Age | null;
  pitch: Pitch | null;
  timbre: Timbre[];
  pace: Pace | null;
  moods: Mood[];
  accent: Accent | null;
  role: string;
  freeText: string;
}

/** Was im Feld `traits` des Entwurfs steht: Merkmale und ob die Beschreibung von Hand geändert ist. */
export interface TraitsDoc {
  traits: VoiceTraits;
  /** Beschreibung von Hand geändert: Merkmale überschreiben sie nicht mehr von selbst. */
  manualPrompt: boolean;
}

export const emptyTraits = (): VoiceTraits => ({
  gender: null,
  age: null,
  pitch: null,
  timbre: [],
  pace: null,
  moods: [],
  accent: null,
  role: "",
  freeText: "",
});

// ---- Beschreibung ------------------------------------------------------------------------------

const SUBJECT: Record<Gender | "any", Record<Age | "any", string>> = {
  male: {
    child: "Ein Junge",
    young: "Ein junger Mann",
    middle: "Ein Mann mittleren Alters",
    older: "Ein älterer Mann",
    old: "Ein alter Mann",
    any: "Ein Mann",
  },
  female: {
    child: "Ein Mädchen",
    young: "Eine junge Frau",
    middle: "Eine Frau mittleren Alters",
    older: "Eine ältere Frau",
    old: "Eine alte Frau",
    any: "Eine Frau",
  },
  neutral: {
    child: "Ein Kind",
    young: "Eine junge Person",
    middle: "Eine Person mittleren Alters",
    older: "Eine ältere Person",
    old: "Eine alte Person",
    any: "Eine Person",
  },
  any: {
    child: "Ein Kind",
    young: "Eine junge Person",
    middle: "Eine Person mittleren Alters",
    older: "Eine ältere Person",
    old: "Eine alte Person",
    any: "",
  },
};

const PITCH_TEXT: Record<Pitch, string> = {
  veryLow: "sehr tiefer Stimme",
  low: "tiefer Stimme",
  medium: "mittlerer Stimmlage",
  high: "hoher Stimme",
  veryHigh: "sehr hoher Stimme",
};

const ACCENT_TEXT: Record<Accent, string> = {
  standard: "Spricht klares Hochdeutsch ohne Akzent.",
  southern: "Spricht mit leicht süddeutschem Akzent.",
  northern: "Spricht mit norddeutscher Färbung.",
  austrian: "Spricht mit österreichischem Akzent.",
  swiss: "Spricht mit schweizerischem Akzent.",
  english: "Spricht Deutsch mit englischem Akzent.",
  none: "",
};

const MOOD_TEXT: Record<Mood, string> = {
  friendly: "freundlich",
  cheerful: "fröhlich",
  serious: "ernst",
  mysterious: "geheimnisvoll",
  fatherly: "väterlich-gütig",
  strict: "streng",
  excited: "aufgeregt",
};

const PACE_TEXT: Record<Pace, string> = {
  slow: "spricht langsam",
  calm: "spricht ruhig und gemütlich",
  normal: "spricht in normalem Tempo",
  lively: "spricht lebhaft",
  fast: "spricht schnell",
};

const TIMBRE_TEXT: Record<Timbre, string> = {
  clear: "klar",
  warm: "warm",
  rough: "rau",
  hoarse: "heiser",
  smoker: "rauchig wie eine Raucherstimme",
  breathy: "hauchig",
  nasal: "nasal",
};

/** „a“, „a und b“, „a, b und c“. */
const joinList = (items: string[]): string => {
  if (items.length <= 1) return items[0] ?? "";
  return `${items.slice(0, -1).join(", ")} und ${items[items.length - 1]}`;
};

const capitalize = (s: string): string =>
  s ? s.charAt(0).toUpperCase() + s.slice(1) : s;

/** Satzende ergänzen, wenn keins da ist. */
const sentence = (s: string): string => {
  const text = s.trim().replace(/\s+/g, " ");
  if (!text) return "";
  return /[.!?…]$/.test(text) ? text : `${text}.`;
};

/**
 * Text auf höchstens `max` Zeichen kürzen, möglichst an einer Wortgrenze, mit „…“.
 * Gezählt wird in UTF-16-Einheiten; das ist nie weniger als die Zeichenzahl, die
 * das Backend prüft, die Grenze hält also in jedem Fall.
 */
export const clipText = (text: string, max: number): string => {
  if (text.length <= max) return text;
  if (max <= 1) return text.slice(0, Math.max(0, max));
  let cut = text.slice(0, max - 1);
  // Kein halbes Ersatzzeichenpaar (Emoji) stehen lassen.
  if (/[\uD800-\uDBFF]$/.test(cut)) cut = cut.slice(0, -1);
  const space = cut.lastIndexOf(" ");
  if (space > max * 0.6) cut = cut.slice(0, space);
  return `${cut.trimEnd()}…`;
};

/** Die fünf Sätze der Beschreibung (leere fallen weg). */
export const promptSentences = (traits: VoiceTraits): string[] => {
  const subject = SUBJECT[traits.gender ?? "any"][traits.age ?? "any"];
  const pitch = traits.pitch ? PITCH_TEXT[traits.pitch] : "";
  const who = subject
    ? sentence(pitch ? `${subject} mit ${pitch}` : subject)
    : pitch
      ? sentence(`Eine Stimme mit ${pitch}`)
      : "";

  const role = traits.role.trim()
    ? sentence(`Rolle: ${clipText(traits.role.trim(), ROLE_MAX)}`)
    : "";

  const accent = traits.accent ? ACCENT_TEXT[traits.accent] : "";

  const moods = traits.moods.map((m) => MOOD_TEXT[m]).filter(Boolean);
  const pace = traits.pace ? PACE_TEXT[traits.pace] : "";
  const mood =
    moods.length > 0
      ? sentence(`Wirkt ${joinList(moods)}${pace ? `, ${pace}` : ""}`)
      : pace
        ? sentence(capitalize(pace))
        : "";

  const timbre = traits.timbre.map((x) => TIMBRE_TEXT[x]).filter(Boolean);
  const sound =
    timbre.length > 0 ? sentence(`Die Stimme klingt ${joinList(timbre)}`) : "";

  return [who, role, accent, mood, sound].filter((s) => s !== "");
};

/**
 * Beschreibung für Gradium aus den Merkmalen: fünf kurze Sätze (Wer, Rolle,
 * Akzent, Stimmung, Klang) und danach der Freitext. Nie länger als
 * {@link PROMPT_MAX} Zeichen: zuerst wird der Freitext gekürzt, dann das Ganze.
 */
export const buildPrompt = (traits: VoiceTraits): string => {
  const core = promptSentences(traits).join(" ");
  const free = sentence(traits.freeText);
  if (!free) return clipText(core, PROMPT_MAX);
  const room = PROMPT_MAX - core.length - (core ? 1 : 0);
  if (room < 20) return clipText(core, PROMPT_MAX);
  const text = core ? `${core} ${clipText(free, room)}` : clipText(free, room);
  return clipText(text, PROMPT_MAX);
};

// ---- Speichern -------------------------------------------------------------------------------

const oneOf = <T extends string>(
  list: readonly T[],
  value: unknown,
): T | null =>
  typeof value === "string" && (list as readonly string[]).includes(value)
    ? (value as T)
    : null;

const manyOf = <T extends string>(list: readonly T[], value: unknown): T[] => {
  if (!Array.isArray(value)) return [];
  const out: T[] = [];
  for (const v of value) {
    const item = oneOf(list, v);
    if (item !== null && !out.includes(item)) out.push(item);
  }
  // In der Reihenfolge der Liste, damit die Beschreibung stabil bleibt.
  return list.filter((x) => out.includes(x));
};

const textOf = (value: unknown, max: number): string =>
  typeof value === "string" ? value.slice(0, max) : "";

/** Merkmale als JSON für das Feld `traits` des Entwurfs. */
export const serializeTraits = (
  traits: VoiceTraits,
  manualPrompt = false,
): string =>
  JSON.stringify({
    v: 1,
    gender: traits.gender,
    age: traits.age,
    pitch: traits.pitch,
    timbre: manyOf(TIMBRES, traits.timbre),
    pace: traits.pace,
    moods: manyOf(MOODS, traits.moods),
    accent: traits.accent,
    role: textOf(traits.role, ROLE_MAX),
    freeText: textOf(traits.freeText, FREE_TEXT_MAX),
    manualPrompt,
  });

/**
 * Merkmale aus dem Feld `traits` eines Entwurfs. Robust gegen leeren Text,
 * kaputtes JSON und unbekannte Werte: was nicht passt, gilt als „keine Angabe“.
 */
export const parseTraits = (raw: string | null | undefined): TraitsDoc => {
  let data: unknown = null;
  try {
    data = raw ? JSON.parse(raw) : null;
  } catch {
    data = null;
  }
  if (!data || typeof data !== "object" || Array.isArray(data)) {
    return { traits: emptyTraits(), manualPrompt: false };
  }
  const o = data as Record<string, unknown>;
  return {
    traits: {
      gender: oneOf(GENDERS, o.gender),
      age: oneOf(AGES, o.age),
      pitch: oneOf(PITCHES, o.pitch),
      timbre: manyOf(TIMBRES, o.timbre),
      pace: oneOf(PACES, o.pace),
      moods: manyOf(MOODS, o.moods),
      accent: oneOf(ACCENTS, o.accent),
      role: textOf(o.role, ROLE_MAX),
      freeText: textOf(o.freeText, FREE_TEXT_MAX),
    },
    manualPrompt: o.manualPrompt === true,
  };
};

// ---- Vorlagen --------------------------------------------------------------------------------

export interface DesignPreset {
  /** Schlüssel der Vorlage; der angezeigte Name kommt aus i18n (`presets.<id>`). */
  id: "santa" | "narrator" | "bedtime" | "grandma" | "robot";
  language: string;
  traits: VoiceTraits;
  probeText: string;
}

export const PHONON_DESIGN_PRESETS: readonly DesignPreset[] = [
  {
    id: "santa",
    language: "de",
    traits: {
      gender: "male",
      age: "old",
      pitch: "low",
      timbre: ["warm", "rough"],
      pace: "calm",
      moods: ["cheerful", "fatherly"],
      accent: "standard",
      role: "Weihnachtsmann, der Kindern am Heiligabend Geschenke bringt",
      freeText: "Leicht rau, mit einem herzhaften, tiefen Lachen",
    },
    probeText:
      "Ho, ho, ho! Na, wen haben wir denn da? Ich habe gehört, ihr wart das ganze Jahr über sehr brav. Dann schauen wir doch mal, was in meinem großen Sack steckt!",
  },
  {
    id: "narrator",
    language: "de",
    traits: {
      gender: "male",
      age: "middle",
      pitch: "low",
      timbre: ["clear", "warm"],
      pace: "calm",
      moods: ["serious"],
      accent: "standard",
      role: "Erzähler eines Hörbuchs",
      freeText: "Deutliche Aussprache, gleichmäßige Betonung",
    },
    probeText:
      "Es war einmal, in einer Zeit, die längst vergessen ist, ein kleines Dorf am Rande eines großen Waldes. Dort begann unsere Geschichte.",
  },
  {
    id: "bedtime",
    language: "de",
    traits: {
      gender: "female",
      age: "young",
      pitch: "medium",
      timbre: ["warm", "breathy"],
      pace: "slow",
      moods: ["friendly"],
      accent: "standard",
      role: "Gutenachtstimme, die Kindern leise eine Geschichte vorliest",
      freeText: "Sanft und leise, beruhigend",
    },
    probeText:
      "Mach es dir gemütlich und kuschel dich in deine Decke. Draußen leuchten schon die Sterne, und der Mond schaut neugierig durchs Fenster.",
  },
  {
    id: "grandma",
    language: "de",
    traits: {
      gender: "female",
      age: "old",
      pitch: "medium",
      timbre: ["warm", "hoarse"],
      pace: "calm",
      moods: ["friendly", "cheerful"],
      accent: "southern",
      role: "Märchenoma, die ihren Enkeln Märchen erzählt",
      freeText: "",
    },
    probeText:
      "Kommt her, ihr Lieben, setzt euch zu mir. Heute erzähle ich euch das Märchen vom tapferen Schneiderlein.",
  },
  {
    id: "robot",
    language: "de",
    traits: {
      gender: "neutral",
      age: null,
      pitch: "medium",
      timbre: ["clear", "nasal"],
      pace: "normal",
      moods: ["serious"],
      accent: "none",
      role: "Freundlicher Roboter aus einem Kinderfilm",
      freeText: "Leicht metallisch und gleichförmig, abgehackte Silben",
    },
    probeText:
      "Guten Tag. Ich bin Robo drei. Meine Batterie ist voll geladen. Wollen wir gemeinsam ein Rätsel lösen?",
  },
];

// ---- Feintuning und Anzeige -----------------------------------------------------------------

/** „Anteil B“ in Prozent (0 bis 100) als Gewicht 0 bis 1. */
export const weightOf = (percent: number): number =>
  Math.min(1, Math.max(0, Math.round(percent) / 100));

/** Regler „Charakter“ auf den erlaubten Bereich (0,5 bis 1,6) begrenzt. */
export const clampCharacter = (value: number): number =>
  Math.min(
    CHARACTER_MAX,
    Math.max(CHARACTER_MIN, Number.isFinite(value) ? value : 1),
  );

/** Anzahl der Kandidaten auf 1 bis 5 begrenzt. */
export const clampSamples = (value: number): number =>
  Math.min(
    SAMPLES_MAX,
    Math.max(
      SAMPLES_MIN,
      Number.isFinite(value) ? Math.round(value) : SAMPLES_DEFAULT,
    ),
  );

/** Darf ein Kandidat (noch) bei Gradium angehört oder übernommen werden? */
export const candidateExpired = (
  expiresAt: string | null | undefined,
  now = Date.now(),
): boolean => {
  if (!expiresAt) return false;
  const t = Date.parse(expiresAt);
  return Number.isFinite(t) && t <= now;
};

/**
 * Übernehmen geht, solange der Kandidat bei Gradium noch gilt, oder wenn die Gradium-Stimme
 * schon angelegt und ihre Kennung gesichert ist (ein früherer Versuch scheiterte erst beim
 * Laden): dann braucht es den Kandidaten nicht mehr.
 */
export const canAdopt = (
  c: {
    expires_at?: string | null;
    adopted?: boolean;
    remote_uid?: string | null;
  },
  now = Date.now(),
): boolean =>
  !c.adopted && (!!c.remote_uid || !candidateExpired(c.expires_at, now));

// ---- Marken für asynchrone Aktionen ---------------------------------------------------------

/** Art einer Aktion (nur zur Unterscheidung und für Tests; die Prüfung ist für alle gleich). */
export type ActionKind =
  | "load"
  | "save"
  | "saveAsNew"
  | "switch"
  | "create"
  | "delete"
  | "close"
  | "generate"
  | "audition"
  | "playCandidate"
  | "adopt"
  | "removeCandidate"
  | "playVersion"
  | "renameVersion"
  | "removeVersion"
  | "tune"
  | "publish"
  | "ab";

/**
 * Marke einer Aktion: Dialogsitzung, aktiver Entwurf, Auswahl-Generation und laufende Nummer
 * beim Start. Nach jedem `await` fragt die Aktion {@link live}, BEVOR sie Zustand setzt, und
 * vor jedem Gradium-Auftrag {@link startNet}.
 */
export interface ActionTicket {
  readonly session: number;
  readonly draftId: string | null;
  /** Auswahl-Generation beim Start: zählt bei jedem Wechsel des aktiven Entwurfs hoch. */
  readonly selection: number;
  readonly n: number;
  readonly kind: ActionKind;
}

/** Sperre der Oberfläche: wer sie hält, was sie anzeigt und ob der Nutzer „Abbrechen“ klickte. */
export interface GuardBusy {
  owner: number;
  value: string;
  cancelled: boolean;
}

/**
 * Gemeinsamer Zustand aller Aktionen eines Dialogs: Sitzung (jedes Öffnen und Schließen zählt
 * hoch), aktiver Entwurf samt Auswahl-Generation, Aktionszähler, wer gerade `busy` hält und die
 * Nummer der laufenden Schließen-Aktion (`closing`).
 */
export interface ActionGuard {
  session: number;
  open: boolean;
  draftId: string | null;
  /** Zählt bei jedem Wechsel des aktiven Entwurfs hoch (A, B, A sind drei Auswahlen). */
  selection: number;
  seq: number;
  busy: GuardBusy | null;
  closing: number | null;
}

export const createGuard = (): ActionGuard => ({
  session: 0,
  open: false,
  draftId: null,
  selection: 0,
  seq: 0,
  busy: null,
  closing: null,
});

/** Dialog öffnet: neue Sitzung, noch kein aktiver Entwurf. */
export const openGuard = (g: ActionGuard): void => {
  g.session += 1;
  g.open = true;
  g.draftId = null;
  g.selection += 1;
  g.closing = null;
};

/** Dialog schließt: alle laufenden Aktionen verlieren ihre Marke. */
export const closeGuard = (g: ActionGuard): void => {
  g.session += 1;
  g.open = false;
};

/** Schließen ist gescheitert, der Dialog bleibt offen (der aktive Entwurf bleibt). */
export const resumeGuard = (g: ActionGuard): void => {
  g.session += 1;
  g.open = true;
};

const ticketOf = (g: ActionGuard, kind: ActionKind): ActionTicket => ({
  session: g.session,
  draftId: g.draftId,
  selection: g.selection,
  n: g.seq,
  kind,
});

/**
 * Neue Aktion. Mit `busy` hält sie die Sperre der Oberfläche, bis sie {@link end}et; läuft
 * schon eine andere Aktion mit Sperre, ist die Antwort `null` (nicht starten). Nur „load“ (der
 * Dialog öffnet) übernimmt die Sperre immer.
 */
export const begin = (
  g: ActionGuard,
  kind: ActionKind,
  busy: string | null = null,
): ActionTicket | null => {
  if (busy !== null && g.busy !== null && kind !== "load") return null;
  g.seq += 1;
  if (busy !== null) g.busy = { owner: g.seq, value: busy, cancelled: false };
  return ticketOf(g, kind);
};

/**
 * Gilt die Marke noch? Nein = Dialog zu oder neu geöffnet, oder eine andere Auswahl aktiv (auch
 * dann, wenn inzwischen wieder derselbe Entwurf gewählt ist: A, B, A).
 */
export const live = (g: ActionGuard, t: ActionTicket): boolean =>
  g.open &&
  g.session === t.session &&
  g.draftId === t.draftId &&
  g.selection === t.selection;

/**
 * Aktion ist fertig. Gibt die Sperre nur frei, wenn sie ihr noch gehört (auch bei ungültiger
 * Marke, damit `busy` nie hängen bleibt); die Antwort sagt, ob freigegeben wurde.
 */
export const end = (g: ActionGuard, t: ActionTicket): boolean => {
  if (g.busy?.owner !== t.n) return false;
  g.busy = null;
  return true;
};

/** Wert der Sperre (`null` = frei). */
export const busyOf = (g: ActionGuard): string | null => g.busy?.value ?? null;

/**
 * Einen Entwurf (oder keinen) als aktiv setzen: nur mit gültiger Marke. Wechselt der Entwurf,
 * zählt die Auswahl-Generation hoch; die Marke selbst gilt danach nicht mehr, die Aktion ist
 * damit zu Ende.
 */
export const activate = (
  g: ActionGuard,
  t: ActionTicket,
  draftId: string | null,
): boolean => {
  if (!live(g, t)) return false;
  if (g.draftId !== draftId) g.selection += 1;
  g.draftId = draftId;
  return true;
};

/** Darf die Aktion das Ergebnis für diesen Entwurf in die Anzeige übernehmen? */
export const mayShow = (
  g: ActionGuard,
  t: ActionTicket,
  draftId: string,
): boolean => live(g, t) && t.draftId === draftId;

// ---- Abbrechen und Schließen ----------------------------------------------------------------

/**
 * „Abbrechen“ geklickt: die laufende Aktion mit Sperre vermerkt es an ihrer Marke. Antwort:
 * gab es eine solche Aktion? (Der Auftrag bei Gradium wird zusätzlich über den Befehl
 * abgebrochen; hier geht es um das, was die Aktion noch NICHT gestartet hat.)
 */
export const cancelBusy = (g: ActionGuard): boolean => {
  if (!g.busy) return false;
  g.busy.cancelled = true;
  return true;
};

/** Hat der Nutzer die Aktion dieser Marke abgebrochen (solange sie die Sperre hält)? */
export const cancelled = (g: ActionGuard, t: ActionTicket): boolean =>
  g.busy?.owner === t.n && g.busy.cancelled;

/**
 * Darf die Aktion jetzt einen Netzauftrag (`commands.phononDesign*`, kostet Gradium-Guthaben)
 * starten? Nur mit gültiger Marke UND ohne „Abbrechen“. Wird unmittelbar vor jedem solchen
 * Aufruf gefragt, nie früher.
 */
export const startNet = (g: ActionGuard, t: ActionTicket): boolean =>
  live(g, t) && !cancelled(g, t);

/**
 * „Schließen“ beginnt: eigene Marke, der Dialog gilt als zu (alle anderen Marken sterben) und
 * die Sperre gehört dem Schließen. `null`, wenn der Dialog nicht offen ist oder schon ein
 * Schließen läuft: es läuft nie mehr als eines.
 */
export const beginClose = (g: ActionGuard): ActionTicket | null => {
  if (!g.open || g.closing !== null) return null;
  closeGuard(g);
  g.seq += 1;
  g.closing = g.seq;
  g.busy = { owner: g.seq, value: "close", cancelled: false };
  return ticketOf(g, "close");
};

/** Ist das noch DAS Schließen (nicht inzwischen neu geöffnet, geschlossen oder abgelöst)? */
export const closeCurrent = (g: ActionGuard, t: ActionTicket): boolean =>
  t.kind === "close" && g.closing === t.n && g.session === t.session && !g.open;

/**
 * Schließen ist fertig. `saved`: der Dialog darf zugehen; sonst bleibt er offen (wieder
 * aufgenommen, der aktive Entwurf bleibt). Antwort: war es noch das aktuelle Schließen? Nur
 * dann darf die Komponente `onClose()` rufen bzw. die Fehlermeldung zeigen.
 */
export const finishClose = (
  g: ActionGuard,
  t: ActionTicket,
  saved: boolean,
): boolean => {
  if (!closeCurrent(g, t)) return false;
  g.closing = null;
  if (!saved) resumeGuard(g);
  return true;
};

// ---- Löschen: wird gelöscht und gelöscht ----------------------------------------------------

/**
 * Buch über Entwürfe, die der Nutzer löschen lässt. Es überlebt das Schließen des Dialogs.
 *
 * - „wird gelöscht“ (`deleting`): ab der Bestätigung im Löschdialog bis zur Antwort des
 *   Löschbefehls. Solange darf dieser Entwurf nie mehr geschrieben werden (auch nicht beim
 *   Schließen) und wird nicht angezeigt.
 * - „gelöscht“ (`gone`): nur nach einem ERFOLGREICHEN Löschbefehl. Nie wegen einer fehlenden
 *   Listenzeile: eine vorübergehend unlesbare Liste löscht nichts.
 *
 * Scheitert das Löschen, ist der Entwurf wieder normal les- und schreibbar.
 */
export interface DeleteLedger {
  readonly deleting: Set<string>;
  readonly gone: Set<string>;
}

export const createLedger = (): DeleteLedger => ({
  deleting: new Set(),
  gone: new Set(),
});

/** Löschbefehl wird abgeschickt. */
export const beginDelete = (l: DeleteLedger, id: string): void => {
  l.deleting.add(id);
};

/** Löschbefehl war erfolgreich: der Entwurf gilt endgültig als weg. */
export const deleteSucceeded = (l: DeleteLedger, id: string): void => {
  l.deleting.delete(id);
  l.gone.add(id);
};

/** Löschbefehl ist gescheitert: der Entwurf ist wieder ein ganz normaler. */
export const deleteFailed = (l: DeleteLedger, id: string): void => {
  l.deleting.delete(id);
};

/** Darf der Entwurf noch geschrieben (gespeichert) werden? */
export const mayWrite = (l: DeleteLedger, id: string): boolean =>
  !l.deleting.has(id) && !l.gone.has(id);

/** Soll der Entwurf aus Liste und Anzeige verschwinden? */
export const isHidden = (l: DeleteLedger, id: string): boolean =>
  l.deleting.has(id) || l.gone.has(id);
