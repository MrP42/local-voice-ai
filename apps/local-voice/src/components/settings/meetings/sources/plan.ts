import type { Aufnahme, Auswahl, Bestand } from "./api";

/** Sicher neu: von selbst angekreuzt und Teil von „Alle neuen auswählen“. */
export const waehlbar = (a: Aufnahme): boolean =>
  a.zustand === "neu" && a.sha256 !== null && a.beginn_ms !== null;

/** Ein Verdacht sperrt nicht: wer die Aufnahme selbst ankreuzt, kann sie laden. */
export const ankreuzbar = (a: Aufnahme): boolean =>
  waehlbar(a) ||
  (a.zustand === "vermutlich_vorhanden" &&
    a.sha256 !== null &&
    a.beginn_ms !== null);

/** Reiter „Neu“: alles, was nicht sicher schon ein Gespräch ist. */
export const istOffen = (a: Aufnahme): boolean =>
  a.zustand === "neu" ||
  a.zustand === "vermutlich_vorhanden" ||
  a.zustand === "nur_online" ||
  a.zustand === "nicht_lesbar";

const zeitfolge = (a: Aufnahme, b: Aufnahme) =>
  (a.beginn_ms ?? 0) - (b.beginn_ms ?? 0) || a.pfad.localeCompare(b.pfad);

/**
 * Ordner und einzeln gewählte Dateien zu einem Bestand: jeder Pfad und jeder Inhalt
 * einmal. `vertreter` nennt zu einer weggelassenen Datei die gleiche in der Liste.
 */
export function vereinen(
  teile: (Bestand | null)[],
): Bestand & { vertreter: Map<string, string> } {
  const aufnahmen = new Map<string, Aufnahme>();
  const jeInhalt = new Map<string, string>();
  const vertreter = new Map<string, string>();
  const vergeben = new Set<string>();
  const gruppen: string[][] = [];
  for (const teil of teile) {
    for (const a of teil?.aufnahmen ?? []) {
      if (aufnahmen.has(a.pfad)) continue;
      const gleich = a.sha256 === null ? undefined : jeInhalt.get(a.sha256);
      if (gleich !== undefined) {
        vertreter.set(a.pfad, gleich);
        continue;
      }
      if (a.sha256 !== null) jeInhalt.set(a.sha256, a.pfad);
      aufnahmen.set(a.pfad, a);
    }
    for (const roh of teil?.gruppen ?? []) {
      const g = [...new Set(roh.map((p) => vertreter.get(p) ?? p))];
      if (g.length < 2 || g.some((p) => vergeben.has(p))) continue;
      g.forEach((p) => vergeben.add(p));
      gruppen.push(g);
    }
  }
  return { aufnahmen: [...aufnahmen.values()], gruppen, vertreter };
}

export interface Ladeschritt {
  auswahl: Auswahl[];
  zusammen: boolean;
}

/**
 * Aus Auswahl und Gruppen die Aufrufe: jede Gruppe mit mindestens zwei gewählten
 * Aufnahmen wird EINE Besprechung, alle übrigen laufen gemeinsam einzeln.
 */
export function ladeplan(
  aufnahmen: Aufnahme[],
  gewaehlt: ReadonlySet<string>,
  gruppen: string[][],
): Ladeschritt[] {
  const offen = new Map(
    aufnahmen
      .filter((a) => gewaehlt.has(a.pfad) && ankreuzbar(a))
      .sort(zeitfolge)
      .map((a) => [a.pfad, { pfad: a.pfad, sha256: a.sha256! }]),
  );
  const schritte: Ladeschritt[] = [];
  for (const gruppe of gruppen) {
    const auswahl = [...offen.values()].filter((a) => gruppe.includes(a.pfad));
    if (auswahl.length < 2) continue;
    auswahl.forEach((a) => offen.delete(a.pfad));
    schritte.push({ auswahl, zusammen: true });
  }
  if (offen.size > 0)
    schritte.push({ auswahl: [...offen.values()], zusammen: false });
  return schritte;
}

/** Wie viele Aufnahmen und wie viele Gespräche der Plan ergibt. */
export const planzahlen = (plan: Ladeschritt[]) => ({
  aufnahmen: plan.reduce((n, s) => n + s.auswahl.length, 0),
  gespraeche: plan.reduce((n, s) => n + (s.zusammen ? 1 : s.auswahl.length), 0),
});

export type Eintrag =
  | { art: "einzeln"; aufnahme: Aufnahme }
  | { art: "gruppe"; aufnahmen: Aufnahme[] };

export interface Tag {
  /** Lokaler Tagesbeginn, `null` ohne bekannte Zeit. */
  datum: Date | null;
  eintraege: Eintrag[];
}

const tagesbeginn = (ms: number) => {
  const d = new Date(ms);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate());
};

/**
 * Die Liste nach lokalen Kalendertagen, neueste zuerst. Eine Gruppe steht am Tag
 * ihrer ersten Aufnahme, innen in zeitlicher Reihenfolge (so wird sie geladen).
 */
export function nachTagen(aufnahmen: Aufnahme[], gruppen: string[][]): Tag[] {
  const tage = new Map<number | null, Tag>();
  const fertig = new Set<string>();
  for (const a of [...aufnahmen].sort((x, y) => zeitfolge(y, x))) {
    if (fertig.has(a.pfad)) continue;
    const pfade = gruppen.find((g) => g.includes(a.pfad));
    const teile = pfade
      ? aufnahmen.filter((x) => pfade.includes(x.pfad)).sort(zeitfolge)
      : [a];
    teile.forEach((x) => fertig.add(x.pfad));
    const beginn = teile[0].beginn_ms;
    const datum = beginn === null ? null : tagesbeginn(beginn);
    const key = datum?.getTime() ?? null;
    if (!tage.has(key)) tage.set(key, { datum, eintraege: [] });
    tage
      .get(key)!
      .eintraege.push(
        teile.length > 1
          ? { art: "gruppe", aufnahmen: teile }
          : { art: "einzeln", aufnahme: a },
      );
  }
  return [...tage.values()].sort(
    (x, y) => (y.datum?.getTime() ?? -1) - (x.datum?.getTime() ?? -1),
  );
}
