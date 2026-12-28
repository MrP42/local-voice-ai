// lva#1256: Zustand des Übersetzungsfelds im Vorlesen als reine Funktion, direkt
// testbar (scripts/feld-zustand.test.mjs). Die Oberfläche meldet Ereignisse; nur
// die hier beschriebenen Übergänge gelten, alles andere lässt den Zustand
// unverändert.
//
// Zustände (`Feld.art`):
//   leer       nichts zu zeigen (kein Original, keine geladene Seite)
//   pruefen    gesperrt, Stillstand noch nicht bestätigt (auch „Stand unbekannt“)
//   lesen      gesperrt, Stillstand bestätigt, die Ablage wird gelesen
//              (auch mit Lesefehler oder abgelaufener Frist)
//   laeuft     gesperrt, ein Auftrag dieser Wahl läuft
//   teilstand  gesperrt, Teilergebnis nach Fehler oder Abbruch
//   bereit     Fassung gelesen und angewandt
// Dazu Sperren, die über jedem Zustand liegen: ein eigener Auftrag (auch für eine
// andere Wahl), ein angefragter Start und die Kennzeichnung „ohne bestätigten
// Stand“. Bearbeitbar ist nur, was `bearbeitbar` bejaht.

export type Wahl = {
  seite: string;
  /** Nummer des gelungenen Ladens der Seite. */
  nr: number;
  original: string;
  lang: string;
};

export type Teil = { kind: "cancelled" | "error"; message: string };

type Gesperrt = {
  wahl: Wahl;
  /** Teilstand derselben Wahl, der sichtbar bleibt. */
  teil: Teil | null;
  /** Lesefehler oder abgelaufene Frist: sichtbar, bis eine Lesung gelingt. */
  fehler: string | null;
};

export type Feld =
  | { art: "leer" }
  | ({ art: "pruefen"; unbekannt: boolean } & Gesperrt)
  | ({ art: "lesen" } & Gesperrt)
  | { art: "laeuft"; wahl: Wahl; fehler: string | null }
  | { art: "teilstand"; wahl: Wahl; teil: Teil }
  | { art: "bereit"; wahl: Wahl };

export type Automat = {
  /** Zählt jede Sperre und Freigabe des Inhalts; Rückrufe gelten nur in ihrer
   *  Generation. Eine Startanfrage zählt nicht: sie ändert nichts am Inhalt. */
  gen: number;
  feld: Feld;
  /** Läuft ein eigener Auftrag (auch für eine andere Wahl)? */
  auftrag: boolean;
  /** Start angefragt: offene Korrekturen werden erst bestätigt. */
  start: boolean;
  /** Auswahl, für die der Kern einen Abbruch angenommen hat. */
  abbruch: string | null;
  /** Ohne bestätigten Stand aus dem Warten entlassen (Original und Sprache). */
  ungeprueft: ReadonlySet<string>;
};

export type Ereignis =
  /** Neue Lesung (Wechsel, erneutes Laden, nach einem Ende): sperrt. */
  | { art: "pruefen"; wahl: Wahl | null; neu: boolean }
  /** Zusätzliche Sperre (ein Strom beginnt). */
  | { art: "sperren" }
  /** Der Kern hat bestätigt: für diese Wahl läuft nichts. */
  | { art: "stillstand" }
  /** Die Statusabfrage ist gescheitert. */
  | { art: "standUnbekannt" }
  /** Der Stand ist wieder bekannt, aber nicht Stillstand. */
  | { art: "standBekannt" }
  /** Zurück zum eigenen laufenden Auftrag dieser Wahl. */
  | { art: "folgt" }
  /** Lesefehler oder Frist; `null`, sobald eine Lesung gelungen ist. */
  | { art: "lesefehler"; fehler: string | null }
  /** Gelesen, nichts Gespeichertes, nur ein Teilergebnis. */
  | { art: "teilstand"; marke: number; teil: Teil }
  /** Gelesen und angewandt. */
  | { art: "bereit"; marke: number }
  | { art: "startAngefragt" }
  | { art: "startEnde" }
  | { art: "auftrag"; wahl: Wahl }
  | { art: "auftragEnde" }
  | { art: "abbruchAngenommen"; auswahl: string }
  | { art: "abbruchErledigt" }
  /** Ausweg nach angenommenem Abbruch: nur lesend und gekennzeichnet. */
  | { art: "ungeprueftFrei"; auswahl: string; schluessel: string };

export const leererAutomat = (): Automat => ({
  gen: 0,
  feld: { art: "leer" },
  auftrag: false,
  start: false,
  abbruch: null,
  ungeprueft: new Set(),
});

/** Schlüssel der Kennzeichnung: Original und Sprache. */
export const markSchluessel = (original: string, lang: string) =>
  `${original}\u0000${lang}`;

export const gleicheWahl = (a: Wahl, b: Wahl) =>
  a.seite === b.seite &&
  a.nr === b.nr &&
  a.original === b.original &&
  a.lang === b.lang;

/** Darf genau diese Wahl bearbeitet, vorgelesen und exportiert werden? */
export const bearbeitbar = (a: Automat, wahl: Wahl | null): boolean =>
  wahl !== null &&
  !a.auftrag &&
  !a.start &&
  a.feld.art === "bereit" &&
  gleicheWahl(a.feld.wahl, wahl) &&
  !a.ungeprueft.has(markSchluessel(wahl.original, wahl.lang));

/** Teilstand, der gerade gezeigt wird. */
export const teilDes = (feld: Feld): Teil | null =>
  feld.art === "pruefen" || feld.art === "lesen" || feld.art === "teilstand"
    ? feld.teil
    : null;

/** Lesefehler, der gerade gilt. */
export const fehlerDes = (feld: Feld): string | null =>
  feld.art === "pruefen" || feld.art === "lesen" || feld.art === "laeuft"
    ? feld.fehler
    : null;

const ohneMarke = (a: Automat, wahl: Wahl): ReadonlySet<string> => {
  const schluessel = markSchluessel(wahl.original, wahl.lang);
  if (!a.ungeprueft.has(schluessel)) return a.ungeprueft;
  const neu = new Set(a.ungeprueft);
  neu.delete(schluessel);
  return neu;
};

/** Gesperrt neu anfangen: alles, was sichtbar war, außer für dieselbe Wahl. */
const geprueft = (feld: Feld, wahl: Wahl, neu: boolean): Feld => ({
  art: "pruefen",
  wahl,
  teil: neu ? null : teilDes(feld),
  fehler: neu ? null : fehlerDes(feld),
  unbekannt: !neu && feld.art === "pruefen" && feld.unbekannt,
});

export function uebergang(a: Automat, e: Ereignis): Automat {
  const { feld } = a;
  switch (e.art) {
    case "pruefen":
      return {
        ...a,
        gen: a.gen + 1,
        feld: e.wahl ? geprueft(feld, e.wahl, e.neu) : { art: "leer" },
      };
    case "sperren":
      return {
        ...a,
        gen: a.gen + 1,
        feld:
          feld.art === "bereit" || feld.art === "teilstand"
            ? geprueft(feld, feld.wahl, false)
            : feld,
      };
    case "stillstand":
      if (feld.art !== "pruefen") return a;
      return {
        ...a,
        feld: {
          art: "lesen",
          wahl: feld.wahl,
          teil: feld.teil,
          fehler: feld.fehler,
        },
      };
    case "standUnbekannt":
    case "standBekannt": {
      const unbekannt = e.art === "standUnbekannt";
      if (feld.art !== "pruefen" || feld.unbekannt === unbekannt) return a;
      return { ...a, feld: { ...feld, unbekannt } };
    }
    case "folgt":
      if (!a.auftrag || (feld.art !== "pruefen" && feld.art !== "lesen"))
        return a;
      return {
        ...a,
        feld: { art: "laeuft", wahl: feld.wahl, fehler: feld.fehler },
      };
    case "lesefehler":
      if (
        feld.art !== "pruefen" &&
        feld.art !== "lesen" &&
        feld.art !== "laeuft"
      )
        return a;
      return { ...a, feld: { ...feld, fehler: e.fehler } };
    case "teilstand":
      if (e.marke !== a.gen || feld.art !== "lesen") return a;
      return {
        ...a,
        feld: { art: "teilstand", wahl: feld.wahl, teil: e.teil },
        ungeprueft: ohneMarke(a, feld.wahl),
      };
    case "bereit":
      if (e.marke !== a.gen || feld.art !== "lesen") return a;
      return {
        ...a,
        gen: a.gen + 1,
        feld: { art: "bereit", wahl: feld.wahl },
        ungeprueft: ohneMarke(a, feld.wahl),
      };
    // Nur die Sperre `start` (siehe `bearbeitbar`), keine Generation: wird der
    // Start verweigert, gilt eine laufende Lesung weiter; sonst bliebe das Feld
    // ohne Ausweg gesperrt. Ein begonnener Auftrag zählt mit `auftrag`.
    case "startAngefragt":
      if (a.start || a.auftrag) return a;
      return { ...a, start: true };
    case "startEnde":
      if (!a.start) return a;
      return { ...a, start: false };
    case "auftrag":
      return {
        ...a,
        gen: a.gen + 1,
        feld: { art: "laeuft", wahl: e.wahl, fehler: null },
        auftrag: true,
        start: false,
        abbruch: null,
      };
    case "auftragEnde":
      return {
        ...a,
        gen: a.gen + 1,
        feld: feld.art === "leer" ? feld : geprueft(feld, feld.wahl, true),
        auftrag: false,
      };
    case "abbruchAngenommen":
      return { ...a, abbruch: e.auswahl };
    case "abbruchErledigt":
      return a.abbruch === null ? a : { ...a, abbruch: null };
    case "ungeprueftFrei": {
      if (a.abbruch !== e.auswahl) return a;
      const ungeprueft = new Set(a.ungeprueft);
      ungeprueft.add(e.schluessel);
      return {
        ...a,
        abbruch: null,
        ungeprueft,
        feld: feld.art === "pruefen" ? { ...feld, unbekannt: false } : feld,
      };
    }
  }
}
