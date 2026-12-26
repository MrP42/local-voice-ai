// lva#1249: Ablage der Übersetzungskorrekturen je Schlüssel (Seite, Original,
// Sprache). Reine Logik ohne React, direkt testbar (scripts/korrektur-ablage.test.mjs).
//
// Regeln:
// 1. Jede Korrektur wird unter dem Schlüssel des Feldes vorgemerkt, auf dem sie
//    entstand, nie unter dem gerade gewählten Ziel.
// 2. Je Schlüssel läuft höchstens ein Schreibauftrag; der neueste Text gewinnt.
//    Ein älterer Auftrag, der später fertig wird, kann den neueren nicht
//    überschreiben, weil der neuere erst danach geschrieben wird.
//    Scheitert das Schreiben, bleibt der Text vorgemerkt und wird erneut versucht.
// 3. Nachschlagen fragt zuerst hier (`offen`), dann den Kern. Niemand muss auf
//    ein laufendes Schreiben warten, auch nicht auf ein hängendes.

export type KorrekturSchluessel = {
  seite: string;
  text: string;
  lang: string;
};

export type Schreiben = (
  schluessel: KorrekturSchluessel,
  wert: string,
) => Promise<{ ok: true } | { ok: false; fehler: string }>;

export type AblageOptionen = {
  /** Ruhezeit nach der letzten Eingabe, bevor geschrieben wird (ms). */
  ruhe?: number;
  /** Wartezeiten der Wiederholungen nach einem Fehler (ms), die letzte gilt weiter. */
  wiederholung?: number[];
  /** Gemeldet nach jedem gelungenen Schreiben. */
  gespeichert?: (schluessel: KorrekturSchluessel, wert: string) => void;
  /** Gemeldet bei jedem Fehler (einmal je Fehlversuch). */
  fehler?: (schluessel: KorrekturSchluessel, meldung: string) => void;
  /** Für Tests austauschbar. */
  uhr?: {
    setTimeout: (f: () => void, ms: number) => unknown;
    clearTimeout: (h: unknown) => void;
  };
};

type Eintrag = {
  schluessel: KorrekturSchluessel;
  /** Noch zu schreibender Text (neuester gewinnt). */
  vorgemerkt: string | null;
  /** Text des laufenden Auftrags. */
  laeuft: string | null;
  zeitgeber: unknown;
  fehlversuche: number;
};

/** Die eine Stelle, die den Schlüssel bildet: der Rand des Originals zählt nicht,
 *  wie im Kern (`store_translation` schneidet ihn ab). */
export const korrekturSchluesselText = (k: KorrekturSchluessel) =>
  JSON.stringify([k.seite, k.text.trim(), k.lang]);

export function korrekturAblage(schreiben: Schreiben, optionen: AblageOptionen = {}) {
  const ruhe = optionen.ruhe ?? 600;
  const wiederholung = optionen.wiederholung ?? [1000, 3000, 10000];
  const uhr = optionen.uhr ?? {
    setTimeout: (f: () => void, ms: number) => globalThis.setTimeout(f, ms),
    clearTimeout: (h: unknown) =>
      globalThis.clearTimeout(h as ReturnType<typeof globalThis.setTimeout>),
  };
  const eintraege = new Map<string, Eintrag>();

  const planen = (e: Eintrag, ms: number) => {
    if (e.zeitgeber !== null) uhr.clearTimeout(e.zeitgeber);
    e.zeitgeber = uhr.setTimeout(() => {
      e.zeitgeber = null;
      starten(e);
    }, ms);
  };

  const aufraeumen = (e: Eintrag) => {
    if (e.vorgemerkt === null && e.laeuft === null && e.zeitgeber === null)
      eintraege.delete(korrekturSchluesselText(e.schluessel));
  };

  const starten = (e: Eintrag) => {
    if (e.laeuft !== null || e.vorgemerkt === null) return;
    const wert = e.vorgemerkt;
    e.vorgemerkt = null;
    e.laeuft = wert;
    const fertig = (ok: boolean, meldung?: string) => {
      e.laeuft = null;
      if (ok) {
        e.fehlversuche = 0;
        optionen.gespeichert?.(e.schluessel, wert);
        // Kam inzwischen Neueres, wird es jetzt geschrieben.
        if (e.vorgemerkt !== null && e.zeitgeber === null) starten(e);
        aufraeumen(e);
        return;
      }
      optionen.fehler?.(e.schluessel, meldung ?? "");
      // Der fehlgeschlagene Text bleibt vorgemerkt, außer es kam Neueres.
      if (e.vorgemerkt === null) e.vorgemerkt = wert;
      const i = Math.min(e.fehlversuche, wiederholung.length - 1);
      e.fehlversuche += 1;
      planen(e, wiederholung[i]);
    };
    let ergebnis: Promise<{ ok: true } | { ok: false; fehler: string }>;
    try {
      ergebnis = schreiben(e.schluessel, wert);
    } catch (err) {
      fertig(false, String(err));
      return;
    }
    ergebnis.then(
      (r) => (r.ok ? fertig(true) : fertig(false, r.fehler)),
      (err) => fertig(false, String(err)),
    );
  };

  const eintrag = (k: KorrekturSchluessel) => {
    const id = korrekturSchluesselText(k);
    let e = eintraege.get(id);
    if (!e) {
      e = { schluessel: { ...k }, vorgemerkt: null, laeuft: null, zeitgeber: null, fehlversuche: 0 };
      eintraege.set(id, e);
    }
    return e;
  };

  return {
    /** Korrektur unter dem Schlüssel des Feldes vormerken; geschrieben wird nach der Ruhezeit. */
    vormerken(k: KorrekturSchluessel, wert: string) {
      const e = eintrag(k);
      e.vorgemerkt = wert;
      e.fehlversuche = 0;
      planen(e, ruhe);
    },
    /** Neuester noch nicht bestätigter Text zu diesem Schlüssel (vorgemerkt oder laufend). */
    offen(k: KorrekturSchluessel): string | null {
      const e = eintraege.get(korrekturSchluesselText(k));
      if (!e) return null;
      return e.vorgemerkt ?? e.laeuft;
    },
    /** Alle Ruhezeiten abbrechen und sofort schreiben (Ansicht verlassen). */
    jetzt() {
      for (const e of eintraege.values()) {
        if (e.zeitgeber !== null) {
          uhr.clearTimeout(e.zeitgeber);
          e.zeitgeber = null;
        }
        starten(e);
      }
    },
    /** Gibt es noch Ungeschriebenes? */
    ausstehend(): boolean {
      for (const e of eintraege.values())
        if (e.vorgemerkt !== null || e.laeuft !== null) return true;
      return false;
    },
  };
}

export type KorrekturAblage = ReturnType<typeof korrekturAblage>;
