/**
 * Eingaben, die verzögert gespeichert werden und beim Beenden nicht verloren
 * gehen dürfen (lva#1449). Ein Eintrag bleibt, bis sein Speichern bestätigt ist:
 * scheitert es, hält er den Wert für den nächsten Versuch. Je Schlüssel läuft
 * höchstens ein Schreibvorgang; kommt dabei Neueres dazu, folgt es danach.
 */
export interface Vormerkung<T> {
  schluessel: string;
  wert: T;
  /** `true`, wenn gespeichert. */
  schreiben: (wert: T) => Promise<boolean>;
  /** Wartezeit in ms; `null`: erst auf Zuruf speichern. */
  warten: number | null;
  /** i18n-Schlüssel der Meldung, falls das Beenden daran scheitert. */
  grund: string;
}

interface Eintrag extends Vormerkung<unknown> {
  timer: ReturnType<typeof setTimeout> | null;
}

/** Eigene Speicherwege (Seitenstand), die nicht über `vormerken` laufen. */
export interface Teilnehmer {
  grund: string;
  offen: () => boolean;
  sichern: () => Promise<unknown>;
}

const eintraege = new Map<string, Eintrag>();
const laeufe = new Map<string, Promise<boolean>>();
const teilnehmer = new Set<Teilnehmer>();
const hoerer = new Set<() => void>();
/** Laufende Nummer jeder Vormerkung und je Schlüssel die letzte. */
let nummer = 0;
const letzte = new Map<string, number>();

const anhalten = (e: Eintrag | undefined): void => {
  if (!e || e.timer === null) return;
  clearTimeout(e.timer);
  e.timer = null;
};

/** Eine neue Eingabe, die verloren gehen kann. */
export const eingabeMelden = (): void => hoerer.forEach((h) => h());

/** Meldet jede neue Eingabe; die Rückgabe meldet den Hörer ab. */
export const beiAusstandEingabe = (h: () => void): (() => void) => {
  hoerer.add(h);
  return () => void hoerer.delete(h);
};

export function vormerken<T>(v: Vormerkung<T>): void {
  anhalten(eintraege.get(v.schluessel));
  const e: Eintrag = {
    ...v,
    schreiben: v.schreiben as (wert: unknown) => Promise<boolean>,
    timer: null,
  };
  if (v.warten !== null)
    e.timer = setTimeout(() => void ausstandSichern(v.schluessel), v.warten);
  eintraege.set(v.schluessel, e);
  letzte.set(v.schluessel, ++nummer);
  eingabeMelden();
}

/** Zeitpunkt für `geaendertSeit`. */
export const ausstandMarke = (): number => nummer;

/** Kam nach `marke` ein neuer Wert für den Schlüssel, auch ein schon gespeicherter? */
export const geaendertSeit = (schluessel: string, marke: number): boolean =>
  (letzte.get(schluessel) ?? 0) > marke;

export const hatAusstand = (schluessel: string): boolean =>
  eintraege.has(schluessel);

/** Der noch nicht gespeicherte Wert; er hat Vorrang vor dem gespeicherten Stand. */
export const ausstandWert = <T>(schluessel: string): T | undefined =>
  eintraege.get(schluessel)?.wert as T | undefined;

async function lauf(schluessel: string): Promise<boolean> {
  for (;;) {
    const e = eintraege.get(schluessel);
    if (!e) return true;
    anhalten(e);
    let gut = false;
    try {
      gut = await e.schreiben(e.wert);
    } catch {
      /* zählt als nicht gespeichert */
    }
    // Inzwischen ersetzt oder verworfen: der neue Stand entscheidet.
    if (eintraege.get(schluessel) !== e) continue;
    if (gut) eintraege.delete(schluessel);
    return gut;
  }
}

/** Sofort speichern; `true`, wenn danach nichts mehr aussteht. Wirft nie. */
export function ausstandSichern(schluessel: string): Promise<boolean> {
  const laufend = laeufe.get(schluessel);
  if (laufend) return laufend;
  if (!eintraege.has(schluessel)) return Promise.resolve(true);
  const neu = lauf(schluessel).finally(() => laeufe.delete(schluessel));
  laeufe.set(schluessel, neu);
  return neu;
}

/** Wie `ausstandSichern` für alle Schlüssel mit diesem Anfang. */
export const ausstandSichernAb = async (anfang: string): Promise<void> => {
  await Promise.all(
    [...eintraege.keys()]
      .filter((k) => k.startsWith(anfang))
      .map(ausstandSichern),
  );
};

/** Der Wert wird nicht mehr gebraucht; wartet, bis kein Schreiben mehr läuft. */
export async function ausstandVerwerfen(schluessel: string): Promise<void> {
  anhalten(eintraege.get(schluessel));
  eintraege.delete(schluessel);
  await laeufe.get(schluessel);
}

export const ausstandTeilnehmer = (t: Teilnehmer): (() => void) => {
  teilnehmer.add(t);
  return () => void teilnehmer.delete(t);
};

/** Vor dem Ende: alles sichern, höchstens `frist` ms. Was blieb, sagt `ausstandGruende`. */
export async function ausstandVorEnde(frist = 3000): Promise<void> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const ende = new Promise<void>((r) => (timer = setTimeout(r, frist)));
  const alles = Promise.allSettled([
    ausstandSichernAb(""),
    ...[...teilnehmer].map(async (t) => t.sichern()),
  ]);
  await Promise.race([alles, ende]);
  clearTimeout(timer);
}

/** Meldungen zu allem, was noch nicht gespeichert ist, jede einmal. */
export const ausstandGruende = (): string[] => [
  ...new Set([
    ...[...teilnehmer].filter((t) => t.offen()).map((t) => t.grund),
    ...[...eintraege.values()].map((e) => e.grund),
  ]),
];
