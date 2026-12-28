// lva#1256: Die Startkennung eines Übersetzungsauftrags entsteht in der
// Oberfläche, vor dem Aufruf. Der Start bleibt offen, bis der Kern genau diese
// Kennung als beendet oder als nie gestartet bestätigt; „kein Auftrag“ heißt
// bis dahin nur „noch nicht angekommen“. Überlebt das Aushängen der Ansicht.

export type OffenerStart = {
  jobId: string;
  original: string;
  lang: string;
  seite: string | null;
  /** Stand, auf dem die Startabsicht aufbaut; `null`: noch keine abgegeben. */
  erwartet: number | null;
  /** Abbruch verlangt: keine weitere Absicht, kein Aufruf mehr. */
  widerrufen?: boolean;
};

const offene = new Map<string, OffenerStart>();

export const neueStartKennung = (): string =>
  globalThis.crypto?.randomUUID?.() ??
  `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 14)}`;

export const merkeStart = (start: OffenerStart) => {
  offene.set(start.jobId, start);
};

export const offenerStart = (jobId: string): OffenerStart | null =>
  offene.get(jobId) ?? null;

export const erledigeStart = (jobId: string) => {
  offene.delete(jobId);
};

/** Jüngster offener Start für dieses Original und diese Sprache. */
export const offenerStartFuer = (
  original: string,
  lang: string,
): OffenerStart | null =>
  [...offene.values()]
    .reverse()
    .find((s) => s.original === original && s.lang === lang) ?? null;
