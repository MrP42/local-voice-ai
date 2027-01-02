/**
 * Nutzung eines Abos (Claude, ChatGPT), wie der Kern sie über die offizielle Schnittstelle der
 * jeweiligen CLI liest (`llm_abo_nutzung`, lva#1345). Die App schätzt nichts: Was der Anbieter nicht
 * meldet, fehlt. Reine Logik ohne Tauri-Aufruf (Test: tests/unit/aboNutzung.test.ts).
 */
export type AboFensterArt = "sitzung" | "woche" | "woche_modell" | "sonstig";

export interface AboFenster {
  art: AboFensterArt;
  /** Modellname bei `woche_modell`. */
  fuer: string | null;
  /** Verbrauchter Anteil in Prozent. */
  prozent: number;
  /** Zeitpunkt des Zurücksetzens (Unix-Sekunden). */
  zurueck_um: number | null;
  dauer_min: number | null;
}

export type AboStatus =
  "ok" | "nicht_verfuegbar" | "nicht_angemeldet" | "fehlt" | "veraltet";

export interface AboNutzung {
  anbieter: "claude" | "codex";
  status: AboStatus;
  fenster: AboFenster[];
  /** Zeitpunkt der Messung (Unix-Sekunden). */
  stand: number;
}

const ARTEN: readonly AboFensterArt[] = [
  "sitzung",
  "woche",
  "woche_modell",
  "sonstig",
];

/** Anzeige rundet ab: 99,6 % ist noch kein erreichtes Limit. */
export const prozentGanz = (f: AboFenster): number =>
  Math.max(0, Math.floor(f.prozent));

export const istErschoepft = (f: AboFenster): boolean => f.prozent >= 100;

/**
 * Fenster, die jetzt noch gelten: Ist der Zeitpunkt des Zurücksetzens vorbei, sagt der alte Wert
 * nichts mehr aus. Reihenfolge: Sitzung, Woche, Woche je Modell, Sonstiges.
 */
export function gueltigeFenster(n: AboNutzung, jetztMs: number): AboFenster[] {
  return n.fenster
    .filter(
      (f) =>
        ARTEN.includes(f.art) &&
        Number.isFinite(f.prozent) &&
        (f.zurueck_um === null || f.zurueck_um * 1000 > jetztMs),
    )
    .sort((a, b) => ARTEN.indexOf(a.art) - ARTEN.indexOf(b.art));
}

/** Nächster Zeitpunkt (ms), zu dem ein noch gültiges Fenster abläuft; `null` ohne einen solchen. */
export function naechsterAblauf(
  liste: AboNutzung[],
  jetztMs: number,
): number | null {
  const zeiten = liste
    .flatMap((n) => gueltigeFenster(n, jetztMs))
    .flatMap((f) => (f.zurueck_um === null ? [] : [f.zurueck_um * 1000]));
  return zeiten.length ? Math.min(...zeiten) : null;
}

/** Uhrzeit, wenn es heute ist, sonst mit Wochentag und Datum (Ortszeit). */
export function zeitText(
  unixSekunden: number,
  jetztMs: number,
  sprache: string,
): string {
  const zeit = new Date(unixSekunden * 1000);
  const uhr: Intl.DateTimeFormatOptions = {
    hour: "2-digit",
    minute: "2-digit",
  };
  const heute = zeit.toDateString() === new Date(jetztMs).toDateString();
  return new Intl.DateTimeFormat(
    sprache,
    heute
      ? uhr
      : { weekday: "short", day: "2-digit", month: "2-digit", ...uhr },
  ).format(zeit);
}
