// lva#1249, lva#1256: Schreibkette je Übersetzungskorrektur (Schlüssel Seite,
// Original, Sprache). Reine Logik ohne React, direkt testbar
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
// 4. Wird das Ziel gelöscht, während noch nicht Bestätigtes offen ist, wird
//    nicht mehr geschrieben (`verwaisen`); der Text bleibt hier, bis er
//    ausdrücklich verworfen ist (`verwerfen`).

export type KorrekturSchluessel = {
  seite: string;
  text: string;
  lang: string;
};

type Ergebnis = { ok: true } | { ok: false; fehler: string };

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
  /** Vorläufig nicht schreiben (das Löschen läuft). */
  angehalten: boolean;
  /** Das Ziel gibt es nicht mehr: nie mehr schreiben, nur noch zeigen. */
  verwaist: boolean;
  /** Ausdrücklich verworfen: ein spätes Ende meldet nichts mehr. */
  verworfen: boolean;
};

/** Ein Text, dessen Ziel gelöscht wurde. */
export type Verwaist<K = KorrekturSchluessel> = {
  id: string;
  schluessel: K;
  wert: string;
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
  /** Wartende von `schreibe`: erfahren jedes Ende eines Schreibauftrags, bei
   *  einem Fehlschlag auch, wessen. */
  const warter = new Set<(gescheitert?: K) => void>();
  const melden = (gescheitert?: K) => {
    for (const w of [...warter]) w(gescheitert);
  };
  /** Verwaiste Texte für die Anzeige (stabil bis zur nächsten Änderung). */
  let verwaiste: readonly Verwaist<K>[] = [];
  const hoerer = new Set<() => void>();
  const verwaisteNeu = () => {
    verwaiste = [...eintraege]
      .filter(([, e]) => e.verwaist)
      .map(([id, e]) => ({
        id,
        schluessel: e.schluessel,
        wert: e.vorgemerkt ?? e.laeuft ?? "",
      }));
    for (const h of hoerer) h();
  };

  const stoppeZeitgeber = (e: Eintrag<K>) => {
    if (e.zeitgeber !== null) uhr.clearTimeout(e.zeitgeber);
    e.zeitgeber = null;
  };

  const planen = (e: Eintrag<K>, ms: number) => {
    stoppeZeitgeber(e);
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
    if (e.angehalten || e.verwaist) return;
    const wert = e.vorgemerkt;
    e.vorgemerkt = null;
    e.laeuft = wert;
    const fertig = (ok: boolean, meldung?: string) => {
      e.laeuft = null;
      if (e.verworfen) return melden();
      if (e.verwaist) {
        // Verwaist bleibt verwaist: nur ausdrücklich verwerfen entfernt ihn.
        if (e.vorgemerkt === null) e.vorgemerkt = wert;
        verwaisteNeu();
        melden();
        return;
      }
      if (ok) {
        e.fehlversuche = 0;
        optionen.gespeichert?.(e.schluessel, wert);
        // Kam inzwischen Neueres, wird es jetzt geschrieben.
        if (e.vorgemerkt !== null && e.zeitgeber === null) starten(e);
        aufraeumen(e);
        melden();
        return;
      }
      optionen.fehler?.(e.schluessel, meldung ?? "");
      // Der fehlgeschlagene Text bleibt vorgemerkt, außer es kam Neueres.
      if (e.vorgemerkt === null) e.vorgemerkt = wert;
      const i = Math.min(e.fehlversuche, wiederholung.length - 1);
      e.fehlversuche += 1;
      if (!e.angehalten) planen(e, wiederholung[i]);
      melden(e.schluessel);
    };
    let ergebnis: Promise<Ergebnis>;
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
        angehalten: false,
        verwaist: false,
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
    stoppeZeitgeber(e);
    e.vorgemerkt = null;
    e.verworfen = true;
    eintraege.delete(id);
    if (e.verwaist) verwaisteNeu();
    melden();
  };

  const alle = () => true;
  const jetzt = (passt: (k: K) => boolean = alle) => {
    for (const e of eintraege.values()) {
      if (!passt(e.schluessel)) continue;
      stoppeZeitgeber(e);
      starten(e);
    }
  };
  /** Gibt es Unbestätigtes? Verwaistes zählt nicht: es wird nie geschrieben. */
  const ausstehend = (passt: (k: K) => boolean = alle) => {
    for (const e of eintraege.values())
      if (
        !e.verwaist &&
        (e.vorgemerkt !== null || e.laeuft !== null) &&
        passt(e.schluessel)
      )
        return true;
    return false;
  };

  /**
   * Die passenden Schlüssel sofort schreiben und die Bestätigung abwarten
   * (lva#1256): auch was erst nach einem laufenden Auftrag starten kann oder
   * während des Wartens dazukommt. `false`, sobald eines davon scheitert oder
   * nach `frist` ms noch etwas offen ist; die Texte bleiben dann vorgemerkt.
   */
  const schreibe = (
    passt: (k: K) => boolean,
    frist: number,
  ): Promise<boolean> =>
    new Promise<boolean>((resolve) => {
      let zeit: unknown = null;
      const ende = (ok: boolean) => {
        warter.delete(pruefe);
        if (zeit !== null) uhr.clearTimeout(zeit);
        resolve(ok);
      };
      const pruefe = (gescheitert?: K) => {
        if (gescheitert && passt(gescheitert)) return ende(false);
        jetzt(passt);
        if (!ausstehend(passt)) ende(true);
      };
      warter.add(pruefe);
      zeit = uhr.setTimeout(() => ende(false), frist);
      pruefe();
    });

  const jeden = (passt: (k: K) => boolean, f: (e: Eintrag<K>) => void) => {
    for (const e of eintraege.values()) if (passt(e.schluessel)) f(e);
  };

  return {
    /** Änderung unter dem Schlüssel ihres Dokuments vormerken; geschrieben wird nach der Ruhezeit. */
    vormerken(k: K, wert: string) {
      const e = eintrag(k);
      e.vorgemerkt = wert;
      e.fehlversuche = 0;
      if (e.verwaist) return verwaisteNeu();
      if (!e.angehalten) planen(e, ruhe);
    },
    /** Neuester noch nicht bestätigter Text zu diesem Schlüssel (vorgemerkt oder laufend). */
    offen(k: K): string | null {
      const e = eintraege.get(schluesselText(k));
      if (!e) return null;
      return e.vorgemerkt ?? e.laeuft;
    },
    /** Ausdrücklich verwerfen. */
    verwerfen(k: K) {
      entferne(schluesselText(k));
    },
    /** Das Löschen des Ziels beginnt: vorerst nicht schreiben. */
    anhalten(passt: (k: K) => boolean) {
      jeden(passt, (e) => {
        e.angehalten = true;
        stoppeZeitgeber(e);
      });
    },
    /** Das Löschen ist gescheitert: weiter wie zuvor. */
    fortsetzen(passt: (k: K) => boolean) {
      jeden(passt, (e) => {
        e.angehalten = false;
        if (e.vorgemerkt !== null) planen(e, ruhe);
      });
    },
    /** Das Ziel ist gelöscht: Unbestätigtes bleibt, wird aber nie geschrieben. */
    verwaisen(passt: (k: K) => boolean) {
      jeden(passt, (e) => {
        e.angehalten = false;
        stoppeZeitgeber(e);
        if (e.vorgemerkt === null) e.vorgemerkt = e.laeuft;
        e.verwaist = e.vorgemerkt !== null;
        if (!e.verwaist) aufraeumen(e);
      });
      verwaisteNeu();
      melden();
    },
    /** Texte ohne Ziel, für die Anzeige (stabil bis zur nächsten Änderung). */
    verwaiste: () => verwaiste,
    /** Meldet jede Änderung an `verwaiste`; gibt die Abmeldung zurück. */
    beiVerwaisten(h: () => void) {
      hoerer.add(h);
      return () => {
        hoerer.delete(h);
      };
    },
    /** Alle Ruhezeiten abbrechen und sofort schreiben (Ansicht verlassen). */
    jetzt: () => jetzt(),
    /** Gibt es noch Ungeschriebenes (zu passenden Schlüsseln)? */
    ausstehend,
    /** Die passenden Schlüssel sofort schreiben und bestätigen lassen. */
    schreibe,
  };
}

/** Die Schreibketten der Übersetzungskorrekturen. */
export const korrekturAblage = (
  schreiben: Schreiben,
  optionen: AblageOptionen = {},
) => schreibKetten(korrekturSchluesselText, schreiben, optionen);

export type KorrekturAblage = ReturnType<typeof korrekturAblage>;
