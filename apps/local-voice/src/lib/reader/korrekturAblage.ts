// lva#1249, lva#1256: Schreibketten je Dokument. Übersetzungskorrekturen
// (Schlüssel Seite, Original, Sprache) und KI-Dokumente (Seite, Kennung) haben
// jeweils eine eigene Kette. Reine Logik ohne React, direkt testbar
// (scripts/korrektur-ablage.test.mjs).
//
// Regeln:
// 1. Jede Änderung wird unter dem Schlüssel ihres Dokuments vorgemerkt, auf dem
//    sie entstand, nie unter dem gerade gewählten Ziel.
// 2. Je Schlüssel läuft höchstens ein Schreibauftrag; der neueste Text gewinnt.
//    Ein älterer Auftrag, der später fertig wird, kann den neueren nicht
//    überschreiben, weil der neuere erst danach geschrieben wird.
//    Scheitert das Schreiben, bleibt der Text vorgemerkt und wird erneut
//    versucht; eine Wiederholung schreibt immer den neuesten Stand, nie einen
//    überholten. Ein anderes Dokument verdrängt ihn nicht.
// 3. Nachschlagen fragt zuerst hier (`offen`), dann den Kern. Niemand muss auf
//    ein laufendes Schreiben warten, auch nicht auf ein hängendes.

export type KorrekturSchluessel = {
  seite: string;
  text: string;
  lang: string;
};

type Ergebnis =
  | { ok: true }
  /** `endgueltig`: das Ziel gibt es nicht mehr, Wiederholen hilft nie. */
  | { ok: false; fehler: string; endgueltig?: boolean };

export type Schreiben = (
  schluessel: KorrekturSchluessel,
  wert: string,
) => Promise<Ergebnis>;

export type AblageOptionen<K = KorrekturSchluessel> = {
  /** Ruhezeit nach der letzten Eingabe, bevor geschrieben wird (ms). */
  ruhe?: number;
  /** Wartezeiten der Wiederholungen nach einem Fehler (ms), die letzte gilt weiter. */
  wiederholung?: number[];
  /** Gemeldet nach jedem gelungenen Schreiben. */
  gespeichert?: (schluessel: K, wert: string) => void;
  /** Gemeldet bei jedem Fehler (einmal je Fehlversuch). */
  fehler?: (schluessel: K, meldung: string) => void;
  /** Endgültig nicht schreibbar (`endgueltig`): der neueste Text wird aus der
   *  Ablage genommen und hier einmal übergeben, nie still verworfen. */
  entfallen?: (schluessel: K, wert: string, meldung: string) => void;
  /** Für Tests austauschbar. */
  uhr?: {
    setTimeout: (f: () => void, ms: number) => unknown;
    clearTimeout: (h: unknown) => void;
  };
};

type Eintrag<K> = {
  schluessel: K;
  /** Noch zu schreibender Text (neuester gewinnt). */
  vorgemerkt: string | null;
  /** Text des laufenden Auftrags. */
  laeuft: string | null;
  zeitgeber: unknown;
  fehlversuche: number;
  /** Das Dokument gibt es nicht mehr: nichts mehr schreiben, nichts melden. */
  verworfen: boolean;
};

/** Die eine Stelle, die den Schlüssel bildet: der Rand des Originals zählt nicht,
 *  wie im Kern (`store_translation` schneidet ihn ab). */
export const korrekturSchluesselText = (k: KorrekturSchluessel) =>
  JSON.stringify([k.seite, k.text.trim(), k.lang]);

export function schreibKetten<K extends object>(
  schluesselText: (k: K) => string,
  schreiben: (k: K, wert: string) => Promise<Ergebnis>,
  optionen: AblageOptionen<K> = {},
) {
  const ruhe = optionen.ruhe ?? 600;
  const wiederholung = optionen.wiederholung ?? [1000, 3000, 10000];
  const uhr = optionen.uhr ?? {
    setTimeout: (f: () => void, ms: number) => globalThis.setTimeout(f, ms),
    clearTimeout: (h: unknown) =>
      globalThis.clearTimeout(h as ReturnType<typeof globalThis.setTimeout>),
  };
  const eintraege = new Map<string, Eintrag<K>>();
  /** Wartende von `schreibeAlles`: erfahren jedes Ende eines Schreibauftrags. */
  const warter = new Set<(gescheitert: boolean) => void>();
  const melden = (gescheitert: boolean) => {
    for (const w of [...warter]) w(gescheitert);
  };

  const planen = (e: Eintrag<K>, ms: number) => {
    if (e.zeitgeber !== null) uhr.clearTimeout(e.zeitgeber);
    e.zeitgeber = uhr.setTimeout(() => {
      e.zeitgeber = null;
      starten(e);
    }, ms);
  };

  const aufraeumen = (e: Eintrag<K>) => {
    if (e.vorgemerkt === null && e.laeuft === null && e.zeitgeber === null)
      eintraege.delete(schluesselText(e.schluessel));
  };

  const starten = (e: Eintrag<K>) => {
    if (e.laeuft !== null || e.vorgemerkt === null) return;
    const wert = e.vorgemerkt;
    e.vorgemerkt = null;
    e.laeuft = wert;
    const fertig = (ok: boolean, meldung?: string, endgueltig?: boolean) => {
      e.laeuft = null;
      if (e.verworfen) return melden(false);
      if (!ok && endgueltig) {
        const neuester = e.vorgemerkt ?? wert;
        const schluessel = e.schluessel;
        // Erst melden, dann entfernen: wer auf das Ende wartet, soll den
        // Hinweis schon haben.
        optionen.entfallen?.(schluessel, neuester, meldung ?? "");
        entferne(schluesselText(schluessel));
        return;
      }
      if (ok) {
        e.fehlversuche = 0;
        optionen.gespeichert?.(e.schluessel, wert);
        // Kam inzwischen Neueres, wird es jetzt geschrieben.
        if (e.vorgemerkt !== null && e.zeitgeber === null) starten(e);
        aufraeumen(e);
        melden(false);
        return;
      }
      optionen.fehler?.(e.schluessel, meldung ?? "");
      // Der fehlgeschlagene Text bleibt vorgemerkt, außer es kam Neueres.
      if (e.vorgemerkt === null) e.vorgemerkt = wert;
      const i = Math.min(e.fehlversuche, wiederholung.length - 1);
      e.fehlversuche += 1;
      planen(e, wiederholung[i]);
      melden(true);
    };
    let ergebnis: Promise<Ergebnis>;
    try {
      ergebnis = schreiben(e.schluessel, wert);
    } catch (err) {
      fertig(false, String(err));
      return;
    }
    ergebnis.then(
      (r) => (r.ok ? fertig(true) : fertig(false, r.fehler, r.endgueltig)),
      (err) => fertig(false, String(err)),
    );
  };

  const eintrag = (k: K) => {
    const id = schluesselText(k);
    let e = eintraege.get(id);
    if (!e) {
      e = {
        schluessel: { ...k },
        vorgemerkt: null,
        laeuft: null,
        zeitgeber: null,
        fehlversuche: 0,
        verworfen: false,
      };
      eintraege.set(id, e);
    }
    return e;
  };

  /** Eintrag samt Vorgemerktem fallen lassen; Wartende erfahren es. */
  const entferne = (id: string) => {
    const e = eintraege.get(id);
    if (!e) return;
    if (e.zeitgeber !== null) uhr.clearTimeout(e.zeitgeber);
    e.zeitgeber = null;
    e.vorgemerkt = null;
    e.verworfen = true;
    eintraege.delete(id);
    melden(false);
  };

  const jetzt = () => {
    for (const e of eintraege.values()) {
      if (e.zeitgeber !== null) {
        uhr.clearTimeout(e.zeitgeber);
        e.zeitgeber = null;
      }
      starten(e);
    }
  };
  const ausstehend = () => {
    for (const e of eintraege.values())
      if (e.vorgemerkt !== null || e.laeuft !== null) return true;
    return false;
  };

  return {
    /** Änderung unter dem Schlüssel ihres Dokuments vormerken; geschrieben wird nach der Ruhezeit. */
    vormerken(k: K, wert: string) {
      const e = eintrag(k);
      e.vorgemerkt = wert;
      e.fehlversuche = 0;
      planen(e, ruhe);
    },
    /** Neuester noch nicht bestätigter Text zu diesem Schlüssel (vorgemerkt oder laufend). */
    offen(k: K): string | null {
      const e = eintraege.get(schluesselText(k));
      if (!e) return null;
      return e.vorgemerkt ?? e.laeuft;
    },
    /** Das Dokument ist gelöscht: Vorgemerktes fallen lassen. */
    verwerfen(k: K) {
      entferne(schluesselText(k));
    },
    /** Alle Ruhezeiten abbrechen und sofort schreiben (Ansicht verlassen). */
    jetzt,
    /** Gibt es noch Ungeschriebenes? */
    ausstehend,
    /**
     * Alles sofort schreiben und die Bestätigung abwarten (Beenden, lva#1256):
     * auch was erst nach einem laufenden Auftrag starten kann oder während des
     * Wartens dazukommt. `false`, sobald ein Schreiben scheitert oder nach
     * `frist` ms noch etwas offen ist; die Texte bleiben dann vorgemerkt.
     */
    schreibeAlles(frist: number): Promise<boolean> {
      return new Promise<boolean>((resolve) => {
        let zeit: unknown = null;
        const ende = (ok: boolean) => {
          warter.delete(pruefe);
          if (zeit !== null) uhr.clearTimeout(zeit);
          resolve(ok);
        };
        const pruefe = (gescheitert: boolean) => {
          if (gescheitert) return ende(false);
          jetzt();
          if (!ausstehend()) ende(true);
        };
        warter.add(pruefe);
        zeit = uhr.setTimeout(() => ende(false), frist);
        pruefe(false);
      });
    },
  };
}

/** Die eine Lesung mit Vorrang (lva#1256): noch nicht Geschriebenes geht vor
 *  dem Kern, auch wenn es erst während des Lesens entstanden ist. */
export async function leseMitVorrang<K, T>(
  ablage: { offen: (k: K) => string | null },
  k: K,
  ausKern: () => Promise<T>,
): Promise<T | string> {
  const vorher = ablage.offen(k);
  if (vorher !== null) return vorher;
  const gelesen = await ausKern();
  return ablage.offen(k) ?? gelesen;
}

/** Die Schreibketten der Übersetzungskorrekturen. */
export const korrekturAblage = (
  schreiben: Schreiben,
  optionen: AblageOptionen = {},
) => schreibKetten(korrekturSchluesselText, schreiben, optionen);

export type KorrekturAblage = ReturnType<typeof korrekturAblage>;
